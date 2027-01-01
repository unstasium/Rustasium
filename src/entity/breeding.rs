// entity/breeding.rs — Reproduction Vanilla (1.20.1) : nourriture par espèce,
// love mode, appariement, bébés.
//
// Vérité : `mcp_reborn/src/main/java/net/minecraft` — `world/entity/animal/
// Animal.java` (`isFood`, `mobInteract`, `usePlayerItem`, `setInLove`,
// `spawnChildFromBreeding`), `world/entity/AgeableMob.java` (âge bébé,
// `getBreedOffspring`), les classes `*Entity.java` pour `isFood` et
// `getBreedOffspring`, `ai/goal/BreedGoal.java` (appariement/naissance) et
// `world/food/Foods.java` (viandes du loup). Chaque entrée de table cite sa
// source ; les simplifications sont listées en fin de doc.
//
// ── Représentation des items ────────────────────────────────────────────────
// Le moteur n'a pas de « vrais » items Vanilla dans l'inventaire :
//   · les items **posables** sont des piles de **bloc** (`ItemStack.item ==
//     false`, cf. `inventory::pickup_stack`) : blé-bloc historique, foin,
//     fleurs, bambou, cactus, champignons, algues… ;
//   · les items **purs** sont des piles d'**item** (`item == true`, id
//     `items.json`) : graines, carottes, pommes, viandes, seaux…
// `food_items`/`love_items` sont donc des **noms de registre** ; la résolution
// d'une pile (`stack_registry_name`) accepte les deux formes (`block_name` ou
// `item_registry_name`). Le **bloc `wheat`** (`WHEAT_BLOCK_ID` = 183) reste le
// stand-in historique du blé (l'item `wheat` n'est pas posable, cf.
// `minecraft_data::items::NON_PLACEABLE`) et résout au nom `wheat`.
//
// ── Nourriture (`Animal.isFood`) ≠ mise en love ─────────────────────────────
// `Animal.mobInteract` (Animal.java:127-149) met en love avec **toute**
// nourriture (`love_items` = `food_items` par défaut). Les équidés overrident
// `handleEating` :
//   · cheval/âne/mule (`AbstractHorse.handleEating`, AbstractHorse.java:446-
//     511) : seuls **carotte d'or, pomme d'or, pomme d'or enchantée** mettent
//     en love (si apprivoisé, adulte, pas déjà en love) ; blé/sucre/foin/
//     pomme soignent, font grandir le bébé (`ageUp(i)`) et augmentent le
//     tempérament (`Temper`, max 100) ;
//   · lama (`Llama.handleEating`, Llama.java:178-226) : seul le **foin** met
//     en love (le blé soigne/tempère, max 30) ;
//   · chameau (`Camel.handleEating`, Camel.java:350-397) : toujours apprivoisé
//     (`Camel.isTamed` → true), le cactus soigne (+2), met en love et fait
//     grandir le bébé (`ageUp(10)`).
// `fedFood` consomme toujours une unité (hors créatif), même quand le flag
// `handleEating` est faux (retour PASS Vanilla).
//
// ── Mobs reproductibles (liste exacte) ──────────────────────────────────────
// 24 espèces : `Animal`/`AbstractHorse` + `AgeableMob` dont `isFood` n'est pas
// `false` et `getBreedOffspring` non `null`. Sont **exclus** malgré leur classe
// `Animal` : perroquet (`Parrot.isFood` → false, `getBreedOffspring` → null,
// Parrot.java:279-296), ours polaire (`PolarBear.isFood` → false,
// PolarBear.java:73), mule et chevaux squelette/zombie (`canMate` → false,
// AbstractHorse.java:845), villageois (reproduction `VillagerMakeLove`, hors
// `Animal`). NOTE : `MobKind::is_breedable()` (registre) reste le drapeau d'IA
// de `mob.rs` et inclut perroquet/ours polaire ; **cette** liste gouverne le
// nourrissage et les naissances (`can_feed`, `resolve_breeding`).
// La mule accepte néanmoins la nourriture héritée d'`AbstractHorse` (soins,
// tempérament, âge) mais reste stérile ; les chevaux squelette/zombie
// n'ont pas de branche nourriture (`mobInteract` → PASS si non apprivoisés).
//
// ── Apprivoisement (`mobInteract` + `Item.interactLivingEntity`) ───────────
// Porté dans `interact_with_item` / `interact_with_item_ctx` :
//   · loup : os sur loup sauvage non en colère → consommé, `nextInt(3) == 0`
//     → `tame` + `Owner` + `orderedToSit(true)` + 20 PV (`Wolf.mobInteract`) ;
//     loup apprivoisé : viande soigne tant que PV < max (nutrition), sinon
//     `Animal.mobInteract` (love/âge) ; collier teintable par le propriétaire ;
//     main vide/objet non consommé possédé → bascule assis ;
//   · chat : poisson cru/cuit sur chat sauvage → consommé, `nextInt(3) == 0`
//     → dompté + assis + propriétaire (son `entity.cat.eat` via
//     `Cat.usePlayerItem`) ; chat dompté possédé : soin par nutrition,
//     collier teintable, main vide → assis ;
//   · ocelot : poisson cru sur ocelot non confiant → consommé,
//     `nextInt(3) == 0` → `Trusting` (NBT) ; une fois confiant,
//     `Animal.mobInteract` (love/âge) ;
//   · perroquet : graines/`pitcher_pod` sur perroquet sauvage → consommé,
//     son `entity.parrot.eat`, `nextInt(10) == 0` → dompté + propriétaire ;
//     cookie → Poison 900 ticks + dégâts mortels ; dompté possédé main vide
//     → assis ;
//   · cheval/âne/mule/lama : nourriture → `fedFood`/`handleEating` ;
//     non apprivoisé + item non alimentaire → `makeMad` (son `*_angry`,
//     SUCCESS sans consommation) ; apprivoisé + accroupi → inventaire (app) ;
//   · chameau : cactus → `fedFood` (toujours apprivoisé) ;
//   · mouton : `DyeItem.interactLivingEntity` (teinture si non tondu,
//     couleur différente, consommation 1 même en créatif, son `item.dye.use`).
//
// ── Bébés (`getBreedOffspring`) ─────────────────────────────────────────────
// Même espèce en général ; cas particuliers cités :
//   · cheval × âne (dans les deux sens) → **mule** (Horse.java:201-209,
//     Donkey.java:49-57) ; cheval × cheval → cheval, âne × âne → âne ;
//   · lama → **lama**, lama de marchand → **lama de marchand** (Llama.java:361-
//     363, TraderLlama.makeNewLlama) ; le croisement lama × lama de marchand
//     (autorisé par `Llama.canMate`, Llama.java:338-340) donne un lama (choix
//     documenté, le parent initiateur n'est pas suivi par le moteur) ;
//   · **mooshroom → mooshroom** (MushroomCow.java:218-225 : `EntityType.
//     MOOSHROOM.create` — contrairement à une note de brief, ce n'est pas une
//     vache) ;
//   · grenouille : `Frog.spawnChildFromBreeding` (Frog.java:225-228) marque
//     la grenouille initiatrice `IS_PREGNANT` (aucun bébé) ; elle pond un bloc
//     `frogspawn` (`LAY_SPAWN`, porté dans `Mob::tick_frog`), qui éclôt en
//     têtards (cf. `world::block::frogspawn`) ;
//   · tortue : `TurtleBreedGoal.breed` (Turtle.java:294-315) pose `HasEgg`,
//     âge 6000 et aucun bébé ; le but `TurtleLayEgg` dépose le bloc
//     `turtle_egg` qui éclôt des bébés (`world::block::turtle_egg`) ;
//   · sniffer : `Sniffer.spawnChildFromBreeding` (Sniffer.java:315-325) dépose
//     un item `sniffer_egg` + son `block.sniffer_egg.plop`, aucun bébé direct.
// Âge : `AgeableMob.BABY_START_AGE` = −24000 ticks (AgeableMob.java:17), −48000
// pour le sniffer (Sniffer.java:391-393) ; échelle de rendu/AABB 0.5.
// Héritage porté par `inherit_offspring` : mouton (mélange de teintures
// Vanilla à 2 couleurs puis tirage parent), chat (robe/collier/propriétaire),
// loup (propriétaire + dompté, collier rouge par défaut), mooshroom (mutation
// 1/1024), renard, lapin, axolotl (rare 1/1200 → bleu), lama (couleur),
// cheval (couleur/marques 4/9–4/9–1/9 et 2/5–2/5–1/5), panda
// (`setGeneFromParents` : gènes principal/caché des parents, mutations 1/32
// chacune ; gènes récessifs Brown/Weak exprimés seulement s'ils sont
// identiques ; faibles = 10 PV, paresseux = vitesse 0,07) et chèvre
// (`Goat.getBreedOffspring` : `initMemories` puis hurlante si le parent choisi
// l'est ou 2 %). Les attributs du poulain (santé/vitesse/saut) restent hérités
// par `inherit_new_horse_foals` (`AbstractHorse.setOffspringAttributes` /
// `createOffspringAttribute`).
// L'XP de reproduction Vanilla (`1 + nextInt(7)` à la position du parent
// initiateur) est émise en orbes (`xp_orb::spawn_xp_orbs`).
//
// ── Simplifications / écarts documentés ─────────────────────────────────────
//   · particules (`ParticleTypes.HEART`, `SMOKE`, `HAPPY_VILLAGER`) :
//     les événements 6/7/18 et 40/41 de l'ocelot sont émis
//     (`Mob::spawn_particle_event` → `MobParticleKind::Heart`/`Smoke`,
//     drainées au tick de l'app : 7 particules, positions `getRandomX(1)`/
//     `getRandomY()+0,5`/`getRandomZ(1)`, vitesses gaussiennes ×0,02) ; les
//     sons sont retournés dans `MobInteraction::sound` et joués par l'app ;
//   · équidés sauvages : monture main vide + ruades (`RunAroundLikeCrazyGoal`,
//     1/50 par tick, `nextInt(maxTemper) < temper` → domptage, sinon
//     tempérament +5 + éjection) portées dans `app/mobs.rs` ; le déplacement
//     de panique du cheval sauvage n'est pas simulé ; `makeMad` (cabrage
//     `HorseAnimState` + son) est porté ; un cheval dompté sans selle n'est pas
//     contrôlable (comme Vanilla) ;
//   · objectifs d'IA d'apprivoisement : `SitWhenOrderedToGoal`,
//     `FollowOwnerGoal` (loup/chat/perroquet), `BegGoal` (loup),
//     `CatRelaxOnOwnerGoal`, `CatLieOnBedGoal`, `CatSitOnBlockGoal`,
//     `OcelotAttackGoal` et `CatAvoidEntityGoal` sont portés par le sélecteur
//     (`ai/tables.rs`/`mob.rs`) ; `FollowMobGoal` (perroquet, priorité 3) est
//     porté par `Goal::FollowMob` et `LandOnOwnersShoulderGoal` par
//     `entity::shoulder`/`app::mobs` ; l'immunité d'attaque envers le
//     propriétaire et les alliés est portée par `ai::targeting`
//     (`can_attack`, `is_allied_to`, `wants_to_attack` — équidés apprivoisés
//     et loups apprivoisés épargnés) ;
//   · variantes : la force du lama (`Strength` 1..=5, stockage
//     `3 × force`, tirage 1..=max des parents + 3 % de bonus borné 5) est
//     portée par `Mob::llama_strength`/`set_llama_strength` et `inherit_offspring`
//     (tapisserie via le slot armure du menu `HorseInventoryMenu`, cf.
//     `container::HorseState`) ; la variante de lapin tirée
//     du biome au spawn naturel est portée (`spawn::rabbit_variant_for_biome`)
//     et le tirage 1/20 de `Rabbit.getBreedOffspring` la consomme via
//     `resolve_breeding_with_biomes` (repli biome ordinaire sans monde) ; le
//     panda est porté :
//     gènes hérités et rendus, état `PandaState` (compteurs `unhappy`/
//     `sneeze`/`eat`, drapeaux, animations, `gotBamboo`/`didBite`), buts
//     `PandaSitGoal`/`PandaLieOnBackGoal`/`PandaSneezeGoal`/`PandaRollGoal`,
//     interaction bambou/gâteau et ramassage (particules `ITEM` de
//     `addEatingParticles` et `SNEEZE` de `afterSneeze` émises par
//     `Mob::tick_panda` vers `MobParticleKind::Item`/`Sneeze` ; `Math.random()`
//     de la composante Y du `vec3` est approché par un flux local déterministe,
//     gel du `PandaPanicGoal` non modélisé côté mobs) ;
//   · axolotl : `Axolotl.usePlayerItem` remplace le seau de poisson tropical
//     par un seau d'eau lors du nourrissage (adulte en love ou bébé) ;
//   · hoglin : `Hoglin.mobInteract` pose `PersistenceRequired` dès qu'une
//     interaction consomme l'action, et `Hoglin.getBreedOffspring` marque le
//     petit persistant ;
//   · seaux de mobs (`Bucketable.bucketMobPickup`) : capture, relâchement et
//     `BucketTag` portés, y compris `Health`, `NoAI`, `Silent`, `NoGravity`,
//     `Glowing`, `Invulnerable` et le nom personnalisé (`setHoverName` →
//     `ItemMeta::custom_name`, réappliqué au relâchement comme
//     `EntityType.appendCustomNameConfig`) ; le contour lumineux de `Glowing`
//     est dessiné par la passe dédiée `render::passes` (`build_glowing`,
//     couleur d'équipe) ;
//   · les bébés nourris (`AgeableMob.ageUp`) suivent exactement la bytecode
//     1.20.1 : `forcedAge` accumule le delta et, si l'âge atteint 0 pendant un
//     `ageUp`, `setAge(forcedAge)` s'applique (comportement Vanilla conservé) ;
//   · restes de contenant (seau vide après un seau de poisson) : non modelés,
//     la pile est consommée ;
//   · naissance au **milieu** des parents (Vanilla : position du parent
//     initiateur, Animal.java:211) ; XP émise à la position du parent
//     initiateur ; les orbes suivent `xp_orb::award` (découpage aux paliers) ;
//   · `LoveCause` n'est pas effacée par `resetLove()` (Vanilla non plus) ;
//   · `TemptGoal` : l'app passe désormais le test par espèce (`is_tempt_item`)
//     au lieu du seul blé ; le comportement `canScare` (chat/ocelot, arrêt si
//     le joueur proche bouge ou tourne) est porté dans `Mob::goal_can_continue` ;
//   · l'app vise le mob le plus proche à portée (`FEED_RANGE`, 5 blocs en
//     créatif) au lieu du raycast d'entité Vanilla.

use cgmath::{InnerSpace, Vector3};

use super::mob::Mob;
use super::registry::MobKind;
use crate::inventory::ItemStack;

// ─────────── Émission des advancements (tame_animal / bred_animals) ─────────
//
// Les appels réels (`App::try_interact_nearest_mob`, `App::update_mobs`) sont
// dans `app/mobs.rs`, hors périmètre de ce lot : le mode capture est armé par
// l'app autour de ces appels (`begin_advancement_capture` /
// `end_advancement_capture`), et les déclencheurs sont drainés puis appliqués
// via `App::apply_advancement_trigger`. Hors capture (tests unitaires purs du
// module), aucun événement n'est mémorisé.

thread_local! {
    static ADVANCEMENT_CAPTURE: std::cell::RefCell<
        Option<Vec<crate::advancements::AdvancementTrigger>>,
    > = const { std::cell::RefCell::new(None) };
}

/// Arme la capture des déclencheurs d'advancement du prochain appel de jeu.
pub fn begin_advancement_capture() {
    ADVANCEMENT_CAPTURE.with(|capture| {
        *capture.borrow_mut() = Some(Vec::new());
    });
}

/// Désarme la capture et retourne les déclencheurs produits.
pub fn end_advancement_capture() -> Vec<crate::advancements::AdvancementTrigger> {
    ADVANCEMENT_CAPTURE.with(|capture| capture.borrow_mut().take().unwrap_or_default())
}

fn emit_advancement(trigger: crate::advancements::AdvancementTrigger) {
    ADVANCEMENT_CAPTURE.with(|capture| {
        if let Some(events) = capture.borrow_mut().as_mut() {
            events.push(trigger);
        }
    });
}

/// Instantané minimal d'un mob pour `TameAnimalTrigger` / `BredAnimalsTrigger`
/// (type, position, drapeaux, effets, variantes de chat/grenouille).
fn advancement_mob_snapshot(mob: &Mob) -> crate::advancements::EntitySnapshotFull {
    use crate::advancements::{
        ActiveEffectSnapshot, EntityFlagsSnapshot, EntitySnapshot, EntitySnapshotFull,
        EntitySubPredicateSnapshot, LocationSnapshot,
    };
    let kind = mob.kind.path();
    let location = LocationSnapshot {
        x: mob.position.x as f64,
        y: mob.position.y as f64,
        z: mob.position.z as f64,
        dimension: "minecraft:overworld".to_string(),
        ..LocationSnapshot::default()
    };
    let sub_predicate = match kind {
        "cat" => Some(EntitySubPredicateSnapshot::Cat {
            variant: format!(
                "minecraft:{}",
                mob.variants
                    .cat
                    .unwrap_or(crate::render::entity::variants::CatVariant::Tabby)
                    .name()
            ),
        }),
        "frog" => Some(EntitySubPredicateSnapshot::Frog {
            variant: format!(
                "minecraft:{}",
                mob.frog
                    .as_ref()
                    .map(|st| st.variant)
                    .unwrap_or_default()
                    .name()
            ),
        }),
        _ => None,
    };
    let effects: Vec<ActiveEffectSnapshot> = mob
        .effects
        .iter()
        .map(|effect| ActiveEffectSnapshot {
            effect: effect.id.clone(),
            amplifier: effect.amplifier,
            duration: effect.duration,
            ambient: effect.ambient,
            visible: effect.show_particles,
        })
        .collect();
    EntitySnapshotFull {
        base: EntitySnapshot {
            kind: kind.to_string(),
            location: Some(location),
            stepping_on: None,
            equipment: None,
            flags: Some(EntityFlagsSnapshot {
                on_fire: mob.fire_ticks > 0,
                sneaking: false,
                sprinting: false,
                swimming: false,
                baby: mob.baby,
            }),
            reference: None,
            nbt: None,
        },
        effects: Some(effects),
        sub_predicate,
        vehicle: None,
        passengers: Vec::new(),
        targeted_entity: None,
        team: None,
    }
}

/// Bloc `wheat` (Prismarine 1.20.1) tenant lieu d'item blé (cf. doc de module).
pub const WHEAT_BLOCK_ID: u16 = 183;
/// Durée du « love mode » après nourrissage (ticks) — `Animal.setInLove`
/// (Animal.java:162-169) : 600.
pub const LOVE_TICKS: i32 = 600;
/// Cooldown des parents après une naissance (ticks) — `PARENT_AGE_AFTER_BREEDING`
/// puis `Animal.setAge(6000)` (Animal.java:34,224-225) : 5 min.
pub const BREED_COOLDOWN_TICKS: i32 = 6000;
/// Durée de croissance d'un bébé (ticks) — `AgeableMob.BABY_START_AGE` = −24000
/// remontant de +1 par tick (AgeableMob.java:17,127-136) : 20 min.
pub const BABY_GROW_TICKS: i32 = 24000;
/// Croissance du bébé sniffer (ticks) — `Sniffer.setBaby` = −48000
/// (Sniffer.java:391-393) : le double des autres `AgeableMob`.
pub const SNIFFER_BABY_GROW_TICKS: i32 = 48000;
/// Distance maximale entre deux parents à la naissance (blocs) — Vanilla :
/// `distanceToSqr < 9.0D` (BreedGoal.java:55) ; choix moteur à ≤ 3 blocs.
pub const BREED_RANGE: f32 = 3.0;
/// Portée de recherche du partenaire (blocs) — `PARTNER_TARGETING.range(8.0)`
/// + `inflate(8.0D)` (BreedGoal.java:12,63).
pub const MATE_RANGE: f32 = 8.0;
/// Portée du `TemptGoal` (blocs) — Vanilla 10.
pub const TEMPT_RANGE: f32 = 10.0;
/// Distance à laquelle le `TemptGoal` cesse d'avancer (blocs) — Vanilla 2.5
/// (`distanceToSqr < 6.25D`).
pub const TEMPT_STOP: f32 = 2.5;
/// Portée du nourrissage au clic droit (blocs) — choix moteur (l'app vise le
/// mob le plus proche, pas le raycast Vanilla).
pub const FEED_RANGE: f32 = 3.5;

/// `Wolf.setTame(true)` : santé maximale d'un loup apprivoisé (`TAME_HEALTH`).
pub const WOLF_TAME_HEALTH: f32 = 20.0;
/// `Wolf.mobInteract` : 1 chance sur 3 d'apprivoiser avec un os.
pub const WOLF_TAME_CHANCE: u32 = 3;
/// `Cat.mobInteract` : 1 chance sur 3 d'apprivoiser avec un poisson cru/cuit.
pub const CAT_TAME_CHANCE: u32 = 3;
/// `Ocelot.mobInteract` : 1 chance sur 3 de devenir confiant.
pub const OCELOT_TRUST_CHANCE: u32 = 3;
/// `Parrot.mobInteract` : 1 chance sur 10 d'apprivoiser avec une graine.
pub const PARROT_TAME_CHANCE: u32 = 10;
/// `AbstractHorse.getMaxTemper()` (Horse/Donkey/Mule) = 100.
pub const HORSE_MAX_TEMPER: i32 = 100;
/// `Llama.getMaxTemper()` = 30.
pub const LLAMA_MAX_TEMPER: i32 = 30;
/// `AbstractHorse` : monture sauvage domptée par `RunAroundLikeCrazyGoal` :
/// tirage `random.nextInt(50) == 0` par tick puis `nextInt(maxTemper) < temper`.
pub const HORSE_BUCK_CHANCE: u32 = 50;
/// Tempérament gagné à chaque ruade ratée (`modifyTemper(5)`).
pub const HORSE_BUCK_TEMPER_GAIN: i32 = 5;

// ── Tables de nourriture (`isFood`), par classe source ──────────────────────

/// Blé — `Animal.isFood` (Animal.java:123-125) : vache, mouton, chèvre,
/// mooshroom (aucune de ces classes n'override `isFood`).
const FOOD_WHEAT: &[&str] = &["wheat"];
/// Cochon — `Pig.FOOD_ITEMS` (Pig.java:53).
const FOOD_PIG: &[&str] = &["carrot", "potato", "beetroot"];
/// Poule — `Chicken.FOOD_ITEMS` (Chicken.java:39).
const FOOD_CHICKEN: &[&str] = &[
    "wheat_seeds",
    "melon_seeds",
    "pumpkin_seeds",
    "beetroot_seeds",
    "torchflower_seeds",
    "pitcher_pod",
];
/// Lapin — `Rabbit.isTemptingItem` (Rabbit.java:307-309).
const FOOD_RABBIT: &[&str] = &["carrot", "golden_carrot", "dandelion"];
/// Chat — `Cat.TEMPT_INGREDIENT` (Cat.java:77).
const FOOD_CAT: &[&str] = &["cod", "salmon"];
/// Ocelot — `Ocelot.TEMPT_INGREDIENT` (Ocelot.java:56).
const FOOD_OCELOT: &[&str] = &["cod", "salmon"];
/// Loup — `Wolf.isFood` : tout item comestible `isMeat()` (Wolf.java:404-407) ;
/// `Foods.java` (viandes) : bœuf, poulet, mouton, porc, lapin, chair putréfiée
/// et leurs versions cuites (le poisson n'est pas `isMeat`).
const FOOD_WOLF: &[&str] = &[
    "beef",
    "cooked_beef",
    "chicken",
    "cooked_chicken",
    "mutton",
    "cooked_mutton",
    "porkchop",
    "cooked_porkchop",
    "rabbit",
    "cooked_rabbit",
    "rotten_flesh",
];
/// Tortue — `Turtle.isFood` (Turtle.java:260-262).
const FOOD_TURTLE: &[&str] = &["seagrass"];
/// Axolotl — `Axolotl.isFood` = tag `axolotl_tempt_items` (Axolotl.java:246-
/// 248) : seau de poisson tropical (tags 1.20.1).
const FOOD_AXOLOTL: &[&str] = &["tropical_fish_bucket"];
/// Abeille — `Bee.isFood` = tag `flowers` (Bee.java:547-549) : `small_flowers`
/// (14) + `tall_flowers` (5) + feuilles/propagule/pétales (tags 1.20.1).
const FOOD_BEE: &[&str] = &[
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "wither_rose",
    "torchflower",
    "sunflower",
    "lilac",
    "peony",
    "rose_bush",
    "pitcher_plant",
    "flowering_azalea_leaves",
    "flowering_azalea",
    "mangrove_propagule",
    "cherry_leaves",
    "pink_petals",
];
/// Panda — `Panda.isFood` (Panda.java:645-647).
const FOOD_PANDA: &[&str] = &["bamboo"];
/// Cheval/âne/mule — `AbstractHorse.FOOD_ITEMS` (AbstractHorse.java:108) ;
/// `isFood` hérité (AbstractHorse.java:528-530).
const FOOD_HORSE: &[&str] = &[
    "wheat",
    "sugar",
    "hay_block",
    "apple",
    "golden_carrot",
    "golden_apple",
    "enchanted_golden_apple",
];
/// Cheval/âne/mule : mise en love — `AbstractHorse.handleEating`
/// (AbstractHorse.java:466-481), après apprivoisement.
const LOVE_HORSE: &[&str] = &["golden_carrot", "golden_apple", "enchanted_golden_apple"];
/// Lama — `Llama.FOOD_ITEMS` (Llama.java:65,174-176).
const FOOD_LLAMA: &[&str] = &["wheat", "hay_block"];
/// Lama : mise en love — `Llama.handleEating` (Llama.java:184-191) : foin.
const LOVE_LLAMA: &[&str] = &["hay_block"];
/// Chameau — `Camel.TEMPTATION_ITEM` (Camel.java:56,318-320) ; `handleEating`
/// met en love avec toute nourriture (Camel.java:350-362). L'ouverture de
/// l'inventaire accroupi (`Camel.mobInteract`) est gérée par `App` avant
/// l'interaction d'item.
const FOOD_CAMEL: &[&str] = &["cactus"];
/// Renard — `Fox.isFood` = tag `fox_food` (Fox.java:538-540).
const FOOD_FOX: &[&str] = &["sweet_berries", "glow_berries"];
/// Grenouille — `Frog.TEMPTATION_ITEM` (Frog.java:69,305-307).
const FOOD_FROG: &[&str] = &["slime_ball"];
/// Hoglin — `Hoglin.isFood` (Hoglin.java:226-228).
const FOOD_HOGLIN: &[&str] = &["crimson_fungus"];
/// Strider — `Strider.FOOD_ITEMS` (Strider.java:78,381-383).
const FOOD_STRIDER: &[&str] = &["warped_fungus"];
/// Perroquet — `Parrot.TAME_FOOD` (Parrot.java:81) : graines et
/// `pitcher_pod` ; `Parrot.isFood` reste `false` (pas de reproduction).
const FOOD_PARROT_TAME: &[&str] = &[
    "wheat_seeds",
    "melon_seeds",
    "pumpkin_seeds",
    "beetroot_seeds",
    "torchflower_seeds",
    "pitcher_pod",
];

/// Sniffer — `Sniffer.isFood` = tag `sniffer_food` (Sniffer.java:412-414).
const FOOD_SNIFFER: &[&str] = &["torchflower_seeds"];

/// Les 24 espèces reproductibles Vanilla (cf. doc de module) ; `MobKind::ALL`
/// en compte 79, les autres refusent nourrissage et naissance.
pub const BREEDABLE: [MobKind; 24] = [
    MobKind::Axolotl,
    MobKind::Bee,
    MobKind::Camel,
    MobKind::Cat,
    MobKind::Chicken,
    MobKind::Cow,
    MobKind::Donkey,
    MobKind::Fox,
    MobKind::Frog,
    MobKind::Goat,
    MobKind::Hoglin,
    MobKind::Horse,
    MobKind::Llama,
    MobKind::Mooshroom,
    MobKind::Ocelot,
    MobKind::Panda,
    MobKind::Pig,
    MobKind::Rabbit,
    MobKind::Sheep,
    MobKind::Sniffer,
    MobKind::Strider,
    MobKind::TraderLlama,
    MobKind::Turtle,
    MobKind::Wolf,
];

/// Espèce reproductible (liste exacte, cf. [`BREEDABLE`]) — à ne pas confondre
/// avec `MobKind::is_breedable()` (drapeau d'IA du registre, qui inclut le
/// perroquet et l'ours polaire, stériles en Vanilla).
pub fn is_breedable(kind: MobKind) -> bool {
    BREEDABLE.contains(&kind)
}

/// Nourriture acceptée (`Animal.isFood`) de l'espèce — noms de registre.
/// Vide si l'espèce ne mange rien de reproductif (perroquet, ours polaire,
/// monstres…). La mule accepte la nourriture du cheval (`isFood` hérité) mais
/// est stérile.
pub fn food_items(kind: MobKind) -> &'static [&'static str] {
    match kind {
        MobKind::Cow | MobKind::Sheep | MobKind::Goat | MobKind::Mooshroom => FOOD_WHEAT,
        MobKind::Pig => FOOD_PIG,
        MobKind::Chicken => FOOD_CHICKEN,
        MobKind::Rabbit => FOOD_RABBIT,
        MobKind::Cat => FOOD_CAT,
        MobKind::Ocelot => FOOD_OCELOT,
        MobKind::Wolf => FOOD_WOLF,
        MobKind::Turtle => FOOD_TURTLE,
        MobKind::Axolotl => FOOD_AXOLOTL,
        MobKind::Bee => FOOD_BEE,
        MobKind::Panda => FOOD_PANDA,
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => FOOD_HORSE,
        MobKind::Llama | MobKind::TraderLlama => FOOD_LLAMA,
        MobKind::Camel => FOOD_CAMEL,
        MobKind::Fox => FOOD_FOX,
        MobKind::Frog => FOOD_FROG,
        MobKind::Hoglin => FOOD_HOGLIN,
        MobKind::Strider => FOOD_STRIDER,
        MobKind::Sniffer => FOOD_SNIFFER,
        // Parrot (Parrot.java:279) et PolarBear (PolarBear.java:73) : `isFood`
        // → false. Chevaux squelette/zombie : `AbstractHorse.mobInteract` sans
        // branche nourriture (AbstractHorse.java:656-681). Le reste : rien.
        _ => &[],
    }
}

/// Items qui mettent effectivement en love (`handleEating`/`mobInteract`) :
/// `food_items` par défaut ; cheval/âne/mule = [`LOVE_HORSE`], lama =
/// [`LOVE_LLAMA`] (cf. doc de module).
pub fn love_items(kind: MobKind) -> &'static [&'static str] {
    match kind {
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => LOVE_HORSE,
        MobKind::Llama | MobKind::TraderLlama => LOVE_LLAMA,
        _ => food_items(kind),
    }
}

/// Nom de registre de la pile : item pur (`items.json`) ou bloc (le moteur
/// range les items posables en piles de bloc). `None` pour une pile vide ou
/// inconnue. Le bloc `wheat` (183) résout en `wheat` même sans registre chargé.
fn stack_registry_name(stack: &ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        return crate::minecraft_data::item_registry_name(stack.id);
    }
    if stack.id == WHEAT_BLOCK_ID {
        return Some("wheat");
    }
    let name = crate::minecraft_data::block_name(stack.id);
    (name != "unknown").then_some(name)
}

/// Nom de registre lisible d'une pile (même résolution que le nourrissage).
pub fn stack_name(stack: &ItemStack) -> Option<&'static str> {
    stack_registry_name(stack)
}

/// `FoodProperties` d'un nom (table `Foods.java` du module `hunger`).
fn food_props(name: &str) -> Option<crate::entity::hunger::FoodProperties> {
    crate::entity::hunger::food_properties(name)
}

/// Couleur de teinture (`DyeItem`) depuis le nom d'item (`red_dye`…).
pub fn dye_color_from_name(name: &str) -> Option<crate::render::entity::variants::SheepColor> {
    use crate::render::entity::variants::SheepColor;
    let stem = name.strip_suffix("_dye")?;
    SheepColor::ALL.iter().copied().find(|color| {
        // `SheepColor::wool_name` = `<stem>_wool`.
        color.wool_name().strip_suffix("_wool") == Some(stem)
    })
}

/// `Animal.isFood` par nom de registre (sans pile).
fn is_food_name(kind: MobKind, name: &str) -> bool {
    food_items(kind).contains(&name)
}

/// Nourriture de tentation (`TemptGoal`) de l'espèce : `food_items` par
/// défaut, exceptions Vanilla :
///   - cheval/âne/mule : `AbstractHorse.addBehaviourGoals` (carotte d'or,
///     pomme d'or, pomme d'or enchantée) ;
///   - lama/lama de marchand : `Llama.registerGoals` (foin) ;
///   - chameau : cactus (`Camel.TEMPTATION_ITEM`).
pub fn is_tempt_item(kind: MobKind, stack: &ItemStack) -> bool {
    let Some(name) = stack_registry_name(stack) else {
        return false;
    };
    let items: &[&str] = match kind {
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => LOVE_HORSE,
        MobKind::Llama | MobKind::TraderLlama => LOVE_LLAMA,
        _ => food_items(kind),
    };
    items.contains(&name)
}

/// `AgeableMob.getSpeedUpSecondsWhenFeeding(int)` (AgeableMob.java:161-163) :
/// argument = âge négatif (`-age`, ticks restants positifs) ;
/// `(int)((float)(remaining / 20) * 0.1F)`.
pub fn speed_up_seconds_when_feeding(remaining_ticks: i32) -> i32 {
    // La division entière par 20 est faite AVANT le cast en float (Java).
    ((remaining_ticks / 20) as f32 * 0.1_f32) as i32
}

/// L'item tenu est-il la nourriture (`isFood`) de cette espèce ?
pub fn is_food_for(kind: MobKind, stack: &ItemStack) -> bool {
    stack_registry_name(stack).is_some_and(|name| food_items(kind).contains(&name))
}

/// L'item tenu met-il cette espèce en love (sous-ensemble `handleEating`) ?
pub fn is_love_item(kind: MobKind, stack: &ItemStack) -> bool {
    stack_registry_name(stack).is_some_and(|name| love_items(kind).contains(&name))
}

/// L'item tenu est-il une nourriture d'au moins une espèce reproductible
/// (équivalent `TemptGoal` multi-espèces du moteur) ?
pub fn is_feed_stack(stack: &ItemStack) -> bool {
    let Some(name) = stack_registry_name(stack) else {
        return false;
    };
    BREEDABLE
        .iter()
        .any(|kind| food_items(*kind).contains(&name))
}

/// Le bloc tenu est-il une nourriture (API historique de `app/mobs.rs`, qui
/// ne voit que les blocs) ?
pub fn is_feed_item(block_id: u16) -> bool {
    is_feed_stack(&ItemStack::new(block_id, 1))
}

/// Ce mob peut-il passer en love maintenant ? (`Animal.canFallInLove` +
/// `mobInteract` : adulte, sans cooldown, pas déjà en love, vivant.)
pub fn can_feed(mob: &Mob) -> bool {
    is_breedable(mob.kind)
        && !mob.baby
        && mob.breed_cooldown <= 0
        && mob.in_love <= 0
        && !mob.is_dead()
}

/// `Animal.usePlayerItem` (Animal.java:151-156) : retire une unité de la pile
/// tenue, sauf en mode instabuild ; vrai si consommée.
pub fn use_player_item(stack: &mut ItemStack, instabuild: bool) -> bool {
    if instabuild || stack.is_empty() {
        return false;
    }
    stack.count -= 1;
    if stack.count == 0 {
        *stack = ItemStack::EMPTY;
    }
    true
}

fn consume_for_interaction(
    stack: &mut ItemStack,
    instabuild: bool,
    out: &mut MobInteraction,
) -> bool {
    if use_player_item(stack, instabuild) {
        out.consumed = true;
        true
    } else {
        false
    }
}

/// `Axolotl.usePlayerItem` (Axolotl.java:431-438) : un seau de poisson
/// tropical tenu pour nourrir un axolotl est remplacé par un seau d'eau,
/// même en créatif (pas de simple décrément).
fn replace_axolotl_bucket_with_water(stack: &mut ItemStack, out: &mut MobInteraction) {
    let Some(water) = crate::minecraft_data::item_id_u16("water_bucket") else {
        // Repli sans registre d'items : comportement générique.
        consume_for_interaction(stack, false, out);
        return;
    };
    *stack = ItemStack::new_item(water, 1);
    out.consumed = true;
}

/// Résultat d'une interaction `mobInteract` Vanilla (1.20.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractResult {
    /// `InteractionResult.PASS` : aucune action, l'item n'est pas consommé.
    Pass,
    /// `InteractionResult.SUCCESS`.
    Success,
    /// `InteractionResult.CONSUME` (chat, etc.).
    Consume,
}

impl InteractResult {
    pub fn consumes_action(self) -> bool {
        !matches!(self, InteractResult::Pass)
    }
}

/// Son à jouer par l'app après une interaction (le moteur audio n'est pas
/// accessible depuis `entity::breeding`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSoundCue {
    pub name: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// Seau de mob produit par `Bucketable.bucketMobPickup` : nom d'item du seau
/// plein et métadonnées (`BucketTag` porté par `ItemMeta`). L'app applique
/// `ItemUtils.createFilledResult` (remplacement/ajout créatif) et le reste.
#[derive(Clone, Debug, PartialEq)]
pub struct BucketPickup {
    pub item_name: &'static str,
    pub meta: Option<crate::minecraft_data::ItemMeta>,
}

/// Effets d'une interaction clic droit sur un mob. Permet aux tests purs de
/// vérifier consommation, amour, apprivoisement, croissance et sons sans
/// passer par `App`.
#[derive(Clone, Debug, PartialEq)]
pub struct MobInteraction {
    pub result: InteractResult,
    /// Une unité de la pile a été retirée (hors créatif).
    pub consumed: bool,
    pub sound: Option<MobSoundCue>,
    /// Le mob vient d'être apprivoisé/rendu confiant.
    pub tamed: bool,
    /// Entrée en love mode (`in_love = 600`).
    pub loved: bool,
    /// Croissance accélérée (`ageUp`).
    pub aged: bool,
    /// PV rendus par la nourriture (`heal`).
    pub healed: f32,
    /// `orderedToSit` basculé.
    pub toggled_sit: bool,
    /// Cookie du perroquet : Poison + dégâts.
    pub poisoned: bool,
    /// Capture au seau d'eau (`Bucketable.bucketMobPickup`) : le joueur reçoit
    /// le seau de mob correspondant et l'entité est retirée.
    pub bucket_pickup: Option<BucketPickup>,
}

impl MobInteraction {
    pub fn pass() -> Self {
        Self {
            result: InteractResult::Pass,
            consumed: false,
            sound: None,
            tamed: false,
            loved: false,
            aged: false,
            healed: 0.0,
            toggled_sit: false,
            poisoned: false,
            bucket_pickup: None,
        }
    }

    /// Vrai si l'interaction a eu un effet (même quand Vanilla renvoie PASS,
    /// ex. `Cat.mobInteract` qui bascule `orderedToSit` ou `fedFood` qui
    /// consomme la nourriture sans flag).
    pub fn changed(&self) -> bool {
        self.result.consumes_action()
            || self.consumed
            || self.tamed
            || self.loved
            || self.aged
            || self.healed > 0.0
            || self.toggled_sit
            || self.poisoned
            || self.bucket_pickup.is_some()
    }
}

/// `TamableAnimal`/`AbstractHorse` : le mob est-il apprivoisé ? Le chameau est
/// toujours apprivoisé en Vanilla (`Camel.isTamed` → true).
pub fn is_tamed(mob: &Mob) -> bool {
    match mob.kind {
        MobKind::Camel => true,
        MobKind::Wolf | MobKind::Cat | MobKind::Parrot => mob.tame,
        kind if crate::entity::mob::is_horse_like(kind) => mob.horse_tamed,
        _ => false,
    }
}

/// `TamableAnimal.isOwnedBy` / `AbstractHorse.getOwnerUUID` : le joueur
/// `player_uuid` est-il le propriétaire du mob ?
pub fn is_owned_by(mob: &Mob, player_uuid: [i32; 4]) -> bool {
    match mob.kind {
        MobKind::Wolf | MobKind::Cat | MobKind::Parrot => {
            mob.tame && mob.owner == Some(player_uuid)
        }
        kind if crate::entity::mob::is_horse_like(kind) => {
            mob.horse_tamed && mob.horse_owner == Some(player_uuid)
        }
        _ => false,
    }
}

/// `Animal.setInLove(Player)` (Animal.java:162-169) : 600 ticks + cause.
pub fn set_in_love(mob: &mut Mob, causer: Option<[i32; 4]>) {
    mob.in_love = LOVE_TICKS;
    if let Some(uuid) = causer {
        mob.love_cause = Some(uuid);
    }
    // `broadcastEntityEvent(18)` : 7 cœurs autour du mob.
    mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Heart, 7, 0.5);
}

/// `Animal.canFallInLove()` : `inLove <= 0`.
/// `Turtle.canFallInLove()` : `super.canFallInLove() && !hasEgg()`.
fn can_fall_in_love(mob: &Mob) -> bool {
    mob.in_love <= 0 && !(mob.kind == crate::entity::registry::MobKind::Turtle && mob.turtle_has_egg())
}

/// `Animal.mobInteract` (Animal.java:127-149) : nourrissage générique
/// (mise en love d'un adulte, croissance d'un bébé).
fn animal_base_interact(
    mob: &mut Mob,
    stack: &mut ItemStack,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    if !is_food_for(mob.kind, stack) {
        out.result = InteractResult::Pass;
        return;
    }
    let age = mob.get_age();
    let axolotl_bucket = mob.kind == MobKind::Axolotl
        && stack_registry_name(stack) == Some("tropical_fish_bucket");
    if age == 0 && can_fall_in_love(mob) {
        if axolotl_bucket {
            replace_axolotl_bucket_with_water(stack, out);
        } else {
            consume_for_interaction(stack, creative, out);
        }
        set_in_love(mob, Some(player_uuid));
        out.loved = true;
        if mob.kind == MobKind::Hoglin {
            mob.persistence_required = true;
        }
        out.result = InteractResult::Success;
        return;
    }
    if mob.baby {
        if axolotl_bucket {
            replace_axolotl_bucket_with_water(stack, out);
        } else {
            consume_for_interaction(stack, creative, out);
        }
        let seconds = speed_up_seconds_when_feeding(-age);
        mob.age_up(seconds, true);
        out.aged = true;
        if mob.kind == MobKind::Hoglin {
            mob.persistence_required = true;
        }
        out.result = InteractResult::Success;
        return;
    }
    out.result = InteractResult::Pass;
}

fn tame_tamable(mob: &mut Mob, player_uuid: [i32; 4], out: &mut MobInteraction) {
    use crate::render::entity::variants::{CatVariant, SheepColor};
    mob.tame = true;
    mob.owner = Some(player_uuid);
    out.tamed = true;
    // `TamableAnimal` événement 7 (`spawnTamingParticles(true)`).
    mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Heart, 7, 0.5);
    match mob.kind {
        MobKind::Wolf => {
            // `Wolf.setTame(true)` : MAX_HEALTH 20 et soin complet.
            mob.health = mob.max_health();
            if mob.variants.wolf_collar.is_none() {
                mob.variants.wolf_collar = Some(SheepColor::Red);
            }
        }
        MobKind::Cat => {
            if mob.variants.cat.is_none() {
                mob.variants.cat = Some(CatVariant::Black);
            }
            if mob.variants.cat_collar.is_none() {
                mob.variants.cat_collar = Some(SheepColor::Red);
            }
        }
        _ => {}
    }
    emit_advancement(crate::advancements::AdvancementTrigger::TameAnimal(Box::new(
        advancement_mob_snapshot(mob),
    )));
}

/// `Wolf.mobInteract` (Wolf.java:319-381).
fn interact_wolf(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    let owner = mob.tame && mob.owner == Some(player_uuid);
    if mob.tame {
        if let Some(n) = name {
            // `isFood && health < maxHealth` : soin par nutrition.
            if is_food_name(MobKind::Wolf, n) && mob.health < mob.max_health() {
                let nutrition = food_props(n).map(|p| p.nutrition).unwrap_or(0) as f32;
                consume_for_interaction(stack, creative, out);
                mob.heal(nutrition);
                out.healed = nutrition;
                out.result = InteractResult::Success;
                return;
            }
            if let Some(color) = dye_color_from_name(n) {
                if owner {
                    if mob.variants.wolf_collar != Some(color) {
                        mob.variants.wolf_collar = Some(color);
                        consume_for_interaction(stack, creative, out);
                        out.result = InteractResult::Success;
                        return;
                    }
                    // Même couleur : Vanilla retourne directement
                    // `super.mobInteract` sans basculer assis.
                    animal_base_interact(mob, stack, player_uuid, creative, out);
                    return;
                }
                animal_base_interact(mob, stack, player_uuid, creative, out);
                return;
            }
        }
        animal_base_interact(mob, stack, player_uuid, creative, out);
        if (!out.result.consumes_action() || mob.baby) && owner {
            mob.sitting = !mob.sitting;
            // `Wolf.mobInteract` : `jumping = false`, `navigation.stop()`,
            // `setTarget(null)`.
            mob.ai.jump = false;
            mob.ai.nav.stop();
            mob.ai.target = None;
            out.toggled_sit = true;
            out.result = InteractResult::Success;
        }
    } else if name == Some("bone") && mob.ai.anger_ticks == 0 {
        consume_for_interaction(stack, creative, out);
        if crate::entity::rand_int(&mut mob.rng, WOLF_TAME_CHANCE) == 0 {
            tame_tamable(mob, player_uuid, out);
            mob.sitting = true;
            mob.ai.nav.stop();
        } else {
            // `Wolf.mobInteract` : événement 6 (7 fumées).
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Smoke, 7, 0.5);
        }
        out.result = InteractResult::Success;
    } else {
        animal_base_interact(mob, stack, player_uuid, creative, out);
    }
}

/// `Cat.mobInteract` (Cat.java:354-413) + `Cat.usePlayerItem`
/// (`entity.cat.eat`).
fn interact_cat(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    let cat_eat = || MobSoundCue {
        name: "entity.cat.eat",
        volume: 1.0,
        pitch: 1.0,
    };
    let owner = mob.tame && mob.owner == Some(player_uuid);
    if mob.tame {
        if owner {
            if let Some(n) = name {
                if let Some(color) = dye_color_from_name(n) {
                    if mob.variants.cat_collar != Some(color) {
                        mob.variants.cat_collar = Some(color);
                        consume_for_interaction(stack, creative, out);
                        out.result = InteractResult::Consume;
                        return;
                    }
                    animal_base_interact(mob, stack, player_uuid, creative, out);
                    return;
                }
                if let Some(props) = food_props(n) {
                    if is_food_name(MobKind::Cat, n) && mob.health < mob.max_health() {
                        consume_for_interaction(stack, creative, out);
                        out.sound = Some(cat_eat());
                        mob.heal(props.nutrition as f32);
                        out.healed = props.nutrition as f32;
                        out.result = InteractResult::Consume;
                        return;
                    }
                }
            }
            let was_food = name.is_some_and(|n| is_food_name(MobKind::Cat, n));
            animal_base_interact(mob, stack, player_uuid, creative, out);
            if was_food && out.consumed {
                out.sound = Some(cat_eat());
            }
            if !out.result.consumes_action() || mob.baby {
                mob.sitting = !mob.sitting;
                // `Cat.mobInteract` : `jumping = false`, `navigation.stop()`,
                // `setTarget(null)`.
                mob.ai.jump = false;
                mob.ai.nav.stop();
                mob.ai.target = None;
                out.toggled_sit = true;
            }
            return;
        }
        let was_food = name.is_some_and(|n| is_food_name(MobKind::Cat, n));
        animal_base_interact(mob, stack, player_uuid, creative, out);
        if was_food && out.consumed {
            out.sound = Some(cat_eat());
        }
        return;
    }
    if name.is_some_and(|n| is_food_name(MobKind::Cat, n)) {
        consume_for_interaction(stack, creative, out);
        out.sound = Some(cat_eat());
        if crate::entity::rand_int(&mut mob.rng, CAT_TAME_CHANCE) == 0 {
            tame_tamable(mob, player_uuid, out);
            mob.sitting = true;
        } else {
            // `Cat.mobInteract` : événement 6.
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Smoke, 7, 0.5);
        }
        out.result = InteractResult::Consume;
        return;
    }
    animal_base_interact(mob, stack, player_uuid, creative, out);
}

/// `Ocelot.mobInteract` (Ocelot.java:158-177) : poisson cru → confiance (1/3).
fn interact_ocelot(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    let is_food = name.is_some_and(|n| is_food_name(MobKind::Ocelot, n));
    if !mob.trusting && is_food {
        consume_for_interaction(stack, creative, out);
        if crate::entity::rand_int(&mut mob.rng, OCELOT_TRUST_CHANCE) == 0 {
            mob.trusting = true;
            out.tamed = true;
            // Événement 41 : 7 cœurs (`spawnTrustingParticles(true)`).
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Heart, 7, 0.5);
        } else {
            // Événement 40 : 7 fumées (`spawnTrustingParticles(false)`).
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Smoke, 7, 0.5);
        }
        out.result = InteractResult::Success;
        return;
    }
    animal_base_interact(mob, stack, player_uuid, creative, out);
}

/// `Parrot.mobInteract` (Parrot.java:236-277) : graines (1/10), cookie
/// empoisonné, puis `orderedToSit` si apprivoisé et possédé.
fn interact_parrot(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    if !mob.tame && name.is_some_and(|n| FOOD_PARROT_TAME.contains(&n)) {
        consume_for_interaction(stack, creative, out);
        let r1 = crate::entity::rand01(&mut mob.rng);
        let r2 = crate::entity::rand01(&mut mob.rng);
        out.sound = Some(MobSoundCue {
            name: "entity.parrot.eat",
            volume: 1.0,
            pitch: 1.0 + (r1 - r2) * 0.2,
        });
        if crate::entity::rand_int(&mut mob.rng, PARROT_TAME_CHANCE) == 0 {
            mob.tame = true;
            mob.owner = Some(player_uuid);
            out.tamed = true;
            // `Parrot.mobInteract` événement 7 (7 cœurs).
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Heart, 7, 0.5);
            // `TamableAnimal.tame` → `TAME_ANIMAL.trigger(player, this)`.
            emit_advancement(crate::advancements::AdvancementTrigger::TameAnimal(Box::new(
                advancement_mob_snapshot(mob),
            )));
        } else {
            // `Parrot.mobInteract` : événement 6 (7 fumées).
            mob.spawn_particle_event(crate::entity::mob::MobParticleKind::Smoke, 7, 0.5);
        }
        out.result = InteractResult::Success;
        return;
    }
    if name == Some("cookie") {
        consume_for_interaction(stack, creative, out);
        mob.effects.add(crate::entity::effect::ActiveEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 0,
            duration: 900,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        out.poisoned = true;
        mob.hurt_kind(f32::MAX, crate::entity::mob::DamageKind::Player);
        out.result = InteractResult::Success;
        return;
    }
    if mob.tame && mob.owner == Some(player_uuid) {
        mob.sitting = !mob.sitting;
        // `Parrot.mobInteract` : `jumping = false`, `navigation.stop()`,
        // `setTarget(null)`.
        mob.ai.jump = false;
        mob.ai.nav.stop();
        mob.ai.target = None;
        out.toggled_sit = true;
        out.result = InteractResult::Success;
        return;
    }
    animal_base_interact(mob, stack, player_uuid, creative, out);
}

fn horse_eat_sound(kind: MobKind) -> &'static str {
    match kind {
        MobKind::Horse => "entity.horse.eat",
        MobKind::Donkey => "entity.donkey.eat",
        MobKind::Mule => "entity.mule.eat",
        MobKind::Llama | MobKind::TraderLlama => "entity.llama.eat",
        MobKind::Camel => "entity.camel.eat",
        _ => "entity.generic.eat",
    }
}

/// `AbstractHorse.getAngrySound()` (`makeMad`, ruades).
pub fn horse_angry_sound(kind: MobKind) -> Option<&'static str> {
    match kind {
        MobKind::Horse => Some("entity.horse.angry"),
        MobKind::Donkey => Some("entity.donkey.angry"),
        MobKind::Mule => Some("entity.mule.angry"),
        MobKind::Llama | MobKind::TraderLlama => Some("entity.llama.angry"),
        _ => None,
    }
}

/// `getMaxTemper()` : 30 pour le lama, 100 pour les autres équidés.
pub fn horse_max_temper(kind: MobKind) -> i32 {
    match kind {
        MobKind::Llama | MobKind::TraderLlama => LLAMA_MAX_TEMPER,
        _ => HORSE_MAX_TEMPER,
    }
}

/// `AbstractHorse.handleEating` (AbstractHorse.java:446-511) et
/// `Llama.handleEating` (Llama.java:178-226). Retourne le booléen Vanilla
/// (`true` = interaction réussie/consommée avec effet).
fn horse_handle_eating(
    mob: &mut Mob,
    name: &str,
    player_uuid: [i32; 4],
    out: &mut MobInteraction,
) -> bool {
    let llama = matches!(mob.kind, MobKind::Llama | MobKind::TraderLlama);
    let (heal, age_seconds, temper_gain, love_item) = if llama {
        match name {
            "wheat" => (2.0f32, 10i32, 3i32, false),
            "hay_block" => (10.0, 90, 6, true),
            _ => (0.0, 0, 0, false),
        }
    } else {
        match name {
            "wheat" => (2.0, 20, 3, false),
            "sugar" => (1.0, 30, 3, false),
            "hay_block" => (20.0, 180, 0, false),
            "apple" => (3.0, 60, 3, false),
            "golden_carrot" => (4.0, 60, 5, true),
            "golden_apple" | "enchanted_golden_apple" => (10.0, 240, 10, true),
            _ => (0.0, 0, 0, false),
        }
    };
    let mut flag = false;
    let tamed = mob.horse_tamed;
    if love_item && tamed && mob.get_age() == 0 && can_fall_in_love(mob) {
        set_in_love(mob, Some(player_uuid));
        out.loved = true;
        flag = true;
    }
    if mob.health < mob.max_health() && heal > 0.0 {
        mob.heal(heal);
        out.healed += heal;
        flag = true;
    }
    if mob.baby && age_seconds > 0 {
        mob.age_up(age_seconds, false);
        out.aged = true;
        flag = true;
    }
    let max_temper = horse_max_temper(mob.kind);
    if temper_gain > 0 && (flag || !tamed) && mob.horse_temper < max_temper {
        mob.horse_temper = (mob.horse_temper + temper_gain).min(max_temper);
        flag = true;
    }
    if flag {
        // `AbstractHorse.handleEating` → `eating()` → `openMouth()`.
        mob.horse_open_mouth();
        let r1 = crate::entity::rand01(&mut mob.rng);
        let r2 = crate::entity::rand01(&mut mob.rng);
        out.sound = Some(MobSoundCue {
            name: horse_eat_sound(mob.kind),
            volume: 1.0,
            pitch: 1.0 + (r1 - r2) * 0.2,
        });
    }
    flag
}

/// `AbstractHorse.fedFood` (AbstractHorse.java:433-444) : consomme toujours
/// une unité (hors créatif), puis `handleEating`.
fn horse_fed_food(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: &str,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    consume_for_interaction(stack, creative, out);
    let flag = horse_handle_eating(mob, name, player_uuid, out);
    out.result = if flag {
        InteractResult::Success
    } else {
        InteractResult::Pass
    };
}

/// `Horse.mobInteract` / `AbstractChestedHorse.mobInteract` pour
/// cheval/âne/mule/lama/lama de marchand (alimentation, colère si sauvage ;
/// selle/coffre/monture restent gérés par l'app).
fn interact_horse_like(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    sneaking: bool,
    out: &mut MobInteraction,
) {
    let flag = !mob.baby && mob.horse_tamed && sneaking;
    if flag {
        out.result = InteractResult::Pass;
        return;
    }
    if let Some(n) = name {
        if is_food_for(mob.kind, stack) {
            horse_fed_food(mob, stack, n, player_uuid, creative, out);
            return;
        }
        if !mob.horse_tamed {
            // `AbstractHorse.mobInteract` : `makeMad()` (cabrage si permis).
            mob.horse_make_mad();
            if let Some(sound) = horse_angry_sound(mob.kind) {
                out.sound = Some(MobSoundCue {
                    name: sound,
                    volume: 0.8,
                    pitch: 1.0,
                });
            }
            out.result = InteractResult::Success;
            return;
        }
    }
    out.result = InteractResult::Pass;
}

/// `Camel.mobInteract` / `Camel.handleEating` (Camel.java:322-397) : le
/// chameau est toujours apprivoisé ; le cactus soigne, met en love et fait
/// grandir le bébé (`ageUp(10)`).
/// `Allay.mobInteract` (Allay.java:271-302) : améthyste donnée à un Allay
/// dansant et duplicable → duplication (cooldown 6000, `CanDuplicate` faux,
/// son `block.amethyst_block.chime` volume 2) ; main vide + item du joueur →
/// main de l'Allay (`LIKED_PLAYER`, son `entity.allay.item_given` volume 2) ;
/// main pleine + clic main vide → rend l'item au joueur, vide l'inventaire
/// (items lâchés via `pending_item_drops`), son `entity.allay.item_taken`.
/// `Dolphin.mobInteract` (Dolphin.java:270-286) : un poisson
/// (`#minecraft:fishes` : morue, saumon, poisson tropical, poisson-globe et
/// leurs versions cuites) donné au dauphin joue `entity.dolphin.eat`, pose
/// `GotFish = true` et consomme 1 item hors créatif.
fn interact_dolphin(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    creative: bool,
    out: &mut MobInteraction,
) {
    const DOLPHIN_FISHES: [&str; 6] = [
        "cod",
        "salmon",
        "tropical_fish",
        "pufferfish",
        "cooked_cod",
        "cooked_salmon",
    ];
    let Some(name) = name else { return };
    if !DOLPHIN_FISHES.contains(&name) {
        return;
    }
    if stack.is_empty() {
        return;
    }
    if let Some(st) = mob.dolphin.as_mut() {
        st.got_fish = true;
    }
    consume_for_interaction(stack, creative, out);
    out.result = InteractResult::Success;
    out.sound = Some(MobSoundCue {
        name: "entity.dolphin.eat",
        volume: 1.0,
        pitch: 1.0,
    });
}

fn interact_allay(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    creative: bool,
    out: &mut MobInteraction,
) {
    let (dancing, can_duplicate) = mob
        .allay
        .as_ref()
        .map(|st| (st.dancing, st.can_duplicate))
        .unwrap_or((false, false));
    let is_amethyst = name == Some("amethyst_shard");
    if dancing && is_amethyst && can_duplicate {
        if let Some(st) = mob.allay.as_mut() {
            st.pending_duplicate = true;
            st.can_duplicate = false;
            st.duplication_cooldown =
                crate::entity::mob::ALLAY_DUPLICATION_COOLDOWN;
        }
        consume_for_interaction(stack, creative, out);
        out.result = InteractResult::Success;
        out.sound = Some(MobSoundCue {
            name: "block.amethyst_block.chime",
            volume: 2.0,
            pitch: 1.0,
        });
        return;
    }
    let main_empty = mob.equipment.main_hand.stack.is_empty();
    let held_empty = stack.count == 0;
    if main_empty && !held_empty {
        let one = ItemStack {
            count: 1,
            ..*stack
        };
        mob.equipment.main_hand.stack = one;
        consume_for_interaction(stack, creative, out);
        if let Some(st) = mob.allay.as_mut() {
            st.liked_player = true;
        }
        out.result = InteractResult::Success;
        out.sound = Some(MobSoundCue {
            name: "entity.allay.item_given",
            volume: 2.0,
            pitch: 1.0,
        });
        return;
    }
    if !main_empty && held_empty {
        let main = mob.equipment.main_hand.stack;
        mob.equipment.main_hand.stack = ItemStack::EMPTY;
        let allay_meta = mob
            .allay
            .as_mut()
            .and_then(|st| st.inventory_meta.take());
        if let Some(inv) = mob.allay.as_mut().and_then(|st| st.inventory.take()) {
            if !inv.is_empty() {
                mob.ai.pending_item_drops.push(crate::entity::mob::MobItemDrop {
                    stack: inv,
                    position: mob.position,
                    velocity: Vector3::new(0.0, 0.2, 0.0),
                    meta: allay_meta,
                    pickup_delay: 0,
                });
            }
        }
        if let Some(st) = mob.allay.as_mut() {
            st.liked_player = false;
        }
        *stack = main;
        out.result = InteractResult::Success;
        out.sound = Some(MobSoundCue {
            name: "entity.allay.item_taken",
            volume: 2.0,
            pitch: 1.0,
        });
        return;
    }
    out.result = InteractResult::Pass;
}

fn interact_camel(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    let Some(n) = name else {
        out.result = InteractResult::Pass;
        return;
    };
    if !is_food_name(MobKind::Camel, n) {
        out.result = InteractResult::Pass;
        return;
    }
    consume_for_interaction(stack, creative, out);
    let mut flag = false;
    if mob.health < mob.max_health() {
        mob.heal(2.0);
        out.healed += 2.0;
        flag = true;
    }
    if mob.get_age() == 0 && can_fall_in_love(mob) {
        set_in_love(mob, Some(player_uuid));
        out.loved = true;
        flag = true;
    }
    if mob.baby {
        mob.age_up(10, false);
        out.aged = true;
        flag = true;
    }
    if flag {
        let r1 = crate::entity::rand01(&mut mob.rng);
        let r2 = crate::entity::rand01(&mut mob.rng);
        out.sound = Some(MobSoundCue {
            name: "entity.camel.eat",
            volume: 1.0,
            pitch: 1.0 + (r1 - r2) * 0.2,
        });
        out.result = InteractResult::Success;
    } else {
        out.result = InteractResult::Pass;
    }
}

/// `Panda.mobInteract` (Panda.java:523-590) : effrayé → PASS ; sur le dos →
/// se relever ; bambou → bébé grandi de 10 % (`ageUp`), adulte libre mis en
/// love, sinon assis + mange + item en main remplacé. Gâteau : ramassé et
/// mangé mais pas une nourriture d'amour (`isFood` = bambou seul).
fn interact_panda(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    player_uuid: [i32; 4],
    creative: bool,
    out: &mut MobInteraction,
) {
    if mob.panda_is_scared() {
        out.result = InteractResult::Pass;
        return;
    }
    if mob.panda.as_ref().is_some_and(|st| st.is_on_back()) {
        if let Some(st) = mob.panda.as_mut() {
            st.set_on_back(false);
        }
        out.result = InteractResult::Success;
        return;
    }
    if name != Some("bamboo") {
        out.result = InteractResult::Pass;
        return;
    }
    // `if (this.getTarget() != null) this.gotBamboo = true;`
    if mob.ai.target.is_some() {
        if let Some(st) = mob.panda.as_mut() {
            st.got_bamboo = true;
        }
    }
    if mob.baby {
        consume_for_interaction(stack, creative, out);
        let age = mob.get_age();
        let seconds = (((-age / 20) as f32) * 0.1) as i32;
        mob.age_up(seconds, true);
        out.aged = true;
        out.result = InteractResult::Success;
        return;
    }
    if mob.get_age() == 0 && can_fall_in_love(mob) {
        consume_for_interaction(stack, creative, out);
        set_in_love(mob, Some(player_uuid));
        out.loved = true;
        out.result = InteractResult::Success;
        return;
    }
    let sitting = mob.panda.as_ref().is_some_and(|st| st.is_sitting());
    if sitting || mob.in_water_flag {
        out.result = InteractResult::Pass;
        return;
    }
    mob.panda_try_to_sit();
    if let Some(st) = mob.panda.as_mut() {
        st.set_eat(true);
    }
    let old = mob.equipment.main_hand.stack;
    if !old.is_empty() && !creative {
        mob.ai.pending_item_drops.push(crate::entity::mob::MobItemDrop {
            stack: old,
            position: Vector3::new(
                mob.position.x,
                mob.position.y + mob.height() * 0.5,
                mob.position.z,
            ),
            velocity: Vector3::new(0.0, 0.2, 0.0),
            meta: None,
            pickup_delay: 0,
        });
    }
    let new_stack = if stack.item {
        ItemStack::new_item(stack.id, 1)
    } else {
        ItemStack::new(stack.id, 1)
    };
    mob.equipment.main_hand.stack = new_stack;
    mob.equipment.main_hand.meta = None;
    mob.equipment.main_hand.raw = None;
    consume_for_interaction(stack, creative, out);
    out.result = InteractResult::Success;
}

/// `Tadpole.mobInteract` (Tadpole.java:113-123) : `slime_ball` (`isFood` =
/// `Frog.TEMPTATION_ITEM`) nourrit et accélère la croissance de 10 % du temps
/// restant ; la capture au seau (`Bucketable.bucketMobPickup`) est traitée
/// avant la branche d'espèce.
fn interact_tadpole(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    creative: bool,
    out: &mut MobInteraction,
) {
    if name != Some("slime_ball") {
        out.result = InteractResult::Pass;
        return;
    }
    consume_for_interaction(stack, creative, out);
    mob.tadpole_feed_age_up();
    out.aged = true;
    out.result = InteractResult::Success;
}

/// `DyeItem.interactLivingEntity` sur un mouton (`Sheep` vivant, non tondu,
/// couleur différente) : teint la laine, consomme 1 (même en créatif dans le
/// code Vanilla), son `item.dye.use`.
fn interact_sheep_dye(
    mob: &mut Mob,
    stack: &mut ItemStack,
    name: Option<&str>,
    out: &mut MobInteraction,
) -> bool {
    let Some(color) = name.and_then(dye_color_from_name) else {
        return false;
    };
    if mob.kind != MobKind::Sheep || mob.is_dead() {
        return false;
    }
    if mob.variants.sheep_sheared.unwrap_or(false) {
        return false;
    }
    let current = mob
        .variants
        .sheep_color
        .unwrap_or(crate::render::entity::variants::SheepColor::White);
    if current == color {
        return false;
    }
    mob.variants.sheep_color = Some(color);
    // `p_41085_.shrink(1)` sans test `instabuild` dans `DyeItem`.
    if !stack.is_empty() {
        stack.count -= 1;
        if stack.count == 0 {
            *stack = ItemStack::EMPTY;
        }
        out.consumed = true;
    }
    out.sound = Some(MobSoundCue {
        name: "item.dye.use",
        volume: 1.0,
        pitch: 1.0,
    });
    out.result = InteractResult::Success;
    true
}

/// Interaction clic droit avec un item tenu (`mobInteract` + `Item.
/// interactLivingEntity` portés). `sneaking` correspond à
/// `Player.isSecondaryUseActive` (inventaire de cheval).
/// Espèce capturable au seau d'eau (`Bucketable`) → `(item du seau, son de
/// remplissage)` d'après `Items.java` (`Items.COD_BUCKET`…) et
/// `getPickupSound()` (AbstractFish/Axolotl/Tadpole).
pub fn bucket_info_for_kind(kind: MobKind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        MobKind::Cod => ("cod_bucket", "item.bucket.fill_fish"),
        MobKind::Salmon => ("salmon_bucket", "item.bucket.fill_fish"),
        MobKind::TropicalFish => ("tropical_fish_bucket", "item.bucket.fill_fish"),
        MobKind::Pufferfish => ("pufferfish_bucket", "item.bucket.fill_fish"),
        MobKind::Axolotl => ("axolotl_bucket", "item.bucket.fill_axolotl"),
        MobKind::Tadpole => ("tadpole_bucket", "item.bucket.fill_tadpole"),
        _ => return None,
    })
}

/// `MobBucketItem` : seau plein → `(espèce, son de vidage)` (`empty_fish` /
/// `empty_axolotl` / `empty_tadpole`).
pub fn mob_bucket_info(item_name: &str) -> Option<(MobKind, &'static str)> {
    Some(match item_name {
        "cod_bucket" => (MobKind::Cod, "item.bucket.empty_fish"),
        "salmon_bucket" => (MobKind::Salmon, "item.bucket.empty_fish"),
        "tropical_fish_bucket" => (MobKind::TropicalFish, "item.bucket.empty_fish"),
        "pufferfish_bucket" => (MobKind::Pufferfish, "item.bucket.empty_fish"),
        "axolotl_bucket" => (MobKind::Axolotl, "item.bucket.empty_axolotl"),
        "tadpole_bucket" => (MobKind::Tadpole, "item.bucket.empty_tadpole"),
        _ => return None,
    })
}

pub fn interact_with_item_ctx(
    mob: &mut Mob,
    stack: &mut ItemStack,
    player_uuid: [i32; 4],
    creative: bool,
    sneaking: bool,
) -> MobInteraction {
    let mut out = MobInteraction::pass();
    if mob.is_dead() {
        return out;
    }
    // `PLAYER_INTERACTED_WITH_ENTITY` utilise la pile **avant** consommation.
    let held_snapshot = stack_registry_name(stack).map(|name| crate::advancements::ItemSnapshot {
        item: name.to_string(),
        count: u32::from(stack.count),
        damage: stack.damage,
        max_damage: stack.max_damage(),
        meta: None,
    });
    let name = stack_registry_name(stack);
    // `Bucketable.bucketMobPickup` (AbstractFish/Axolotl/Tadpole) : seau d'eau
    // sur une entité vivante → seau de mob + retrait de l'entité.
    if name == Some("water_bucket") && !mob.is_dead() {
        if let Some((bucket_item, sound_name)) = bucket_info_for_kind(mob.kind) {
            let meta = crate::minecraft_data::ItemMeta {
                bucket_tag: Some(mob.bucket_tag()),
                // `Bucketable.saveDefaultDataToBucketTag` :
                // `if (hasCustomName()) item.setHoverName(getCustomName())`.
                custom_name: mob.custom_name.clone(),
                ..crate::minecraft_data::ItemMeta::default()
            };
            out.result = InteractResult::Success;
            out.sound = Some(MobSoundCue {
                name: sound_name,
                volume: 1.0,
                pitch: 1.0,
            });
            out.bucket_pickup = Some(BucketPickup {
                item_name: bucket_item,
                meta: Some(meta),
            });
            mob.discarded = true;
            if let Some(item) = held_snapshot {
                emit_player_interacted(mob, item);
            }
            return out;
        }
    }
    match mob.kind {
        MobKind::Wolf => interact_wolf(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Cat => interact_cat(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Ocelot => interact_ocelot(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Parrot => interact_parrot(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Horse
        | MobKind::Donkey
        | MobKind::Mule
        | MobKind::Llama
        | MobKind::TraderLlama => {
            interact_horse_like(mob, stack, name, player_uuid, creative, sneaking, &mut out)
        }
        MobKind::Camel => interact_camel(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Panda => interact_panda(mob, stack, name, player_uuid, creative, &mut out),
        MobKind::Tadpole => interact_tadpole(mob, stack, name, creative, &mut out),
        MobKind::Allay => interact_allay(mob, stack, name, creative, &mut out),
        MobKind::Dolphin => interact_dolphin(mob, stack, name, creative, &mut out),
        _ => {
            if interact_sheep_dye(mob, stack, name, &mut out) {
                // `DyeItem.interactLivingEntity` retourne SUCCESS.
                if let Some(item) = held_snapshot {
                    emit_player_interacted(mob, item);
                }
                return out;
            }
            let was_food = is_food_for(mob.kind, stack);
            animal_base_interact(mob, stack, player_uuid, creative, &mut out);
            if mob.kind == MobKind::Goat && was_food && out.consumed {
                out.sound = Some(MobSoundCue {
                    name: "entity.goat.eat",
                    volume: 1.0,
                    pitch: 0.8 + crate::entity::rand01(&mut mob.rng) * 0.4,
                });
            }
        }
    }
    if out.result.consumes_action() {
        if let Some(item) = held_snapshot {
            emit_player_interacted(mob, item);
        }
    }
    out
}

/// `ServerGamePacketListenerImpl.performInteraction` →
/// `PLAYER_INTERACTED_WITH_ENTITY.trigger(player, itemStack, entity)` quand
/// `InteractionResult.consumesAction()` est vrai.
fn emit_player_interacted(mob: &Mob, item: crate::advancements::ItemSnapshot) {
    // Le joueur n'est pas accessible depuis ce module pur : instantané joueur
    // minimal (type `player`, sans position/équipement → tout prédicat `player`
    // non trivial reste faux, jamais de faux positif). Les conditions des
    // advancements 1.20.1 concernés (`feed_snifflet`, laisse de grenouille)
    // ne portent que `entity`/`item`.
    let player = crate::advancements::EntitySnapshotFull::new(
        crate::advancements::EntitySnapshot {
            kind: "player".to_string(),
            ..crate::advancements::EntitySnapshot::default()
        },
    );
    emit_advancement(
        crate::advancements::AdvancementTrigger::PlayerInteractedWithEntity {
            item,
            entity: Box::new(advancement_mob_snapshot(mob)),
            player: Box::new(player),
        },
    );
}

/// Variante sans accroupissement (API principale/tests).
pub fn interact_with_item(
    mob: &mut Mob,
    stack: &mut ItemStack,
    player_uuid: [i32; 4],
    creative: bool,
) -> MobInteraction {
    interact_with_item_ctx(mob, stack, player_uuid, creative, false)
}

/// Nourrit/tame un mob avec la pile tenue (API historique conservée) :
/// délègue à [`interact_with_item`] et retourne vrai si l'interaction a eu un
/// effet (consommation, amour, croissance, apprivoisement, assise).
pub fn feed_mob_with(mob: &mut Mob, stack: &mut ItemStack, instabuild: bool) -> bool {
    interact_with_item(mob, stack, crate::entity::villager::LOCAL_PLAYER_UUID, instabuild).changed()
}

/// API historique (`app/mobs.rs`) : nourrit au **blé** (bloc `wheat`, stand-in
/// non consommé). Seuls vache/mouton/chèvre/mooshroom acceptent (Vanilla : le
/// blé n'est ni la nourriture du cochon, ni la mise en love du cheval/lama).
pub fn feed_mob(mob: &mut Mob) -> bool {
    feed_mob_with(mob, &mut ItemStack::new(WHEAT_BLOCK_ID, 1), true)
}

/// Éligible au rapprochement : adulte reproductible en love, sans cooldown.
fn can_feed_love(mob: &Mob) -> bool {
    is_breedable(mob.kind)
        && !mob.baby
        && mob.in_love > 0
        && mob.breed_cooldown <= 0
        && !mob.is_dead()
}

/// Deux espèces peuvent-elles s'apparier (`canMate`) ? Même espèce en général ;
/// cheval ↔ âne (`Horse.canMate`, Horse.java:191-199) et lama ↔ lama de
/// marchand (`Llama.canMate`, Llama.java:338-340) en plus.
pub fn can_mate(a: MobKind, b: MobKind) -> bool {
    if a == b {
        return is_breedable(a);
    }
    matches!(
        (a, b),
        (MobKind::Horse, MobKind::Donkey)
            | (MobKind::Donkey, MobKind::Horse)
            | (MobKind::Llama, MobKind::TraderLlama)
            | (MobKind::TraderLlama, MobKind::Llama)
    )
}

/// Espèce du bébé (`getBreedOffspring`) pour un couple compatible, `None` si
/// incompatible. Même espèce sauf cheval × âne → mule (cf. doc de module).
pub fn offspring_kind(a: MobKind, b: MobKind) -> Option<MobKind> {
    if !can_mate(a, b) {
        return None;
    }
    Some(match (a, b) {
        (MobKind::Horse, MobKind::Donkey) | (MobKind::Donkey, MobKind::Horse) => MobKind::Mule,
        (MobKind::Llama, MobKind::TraderLlama) | (MobKind::TraderLlama, MobKind::Llama) => {
            MobKind::Llama
        }
        _ => a,
    })
}

/// Durée de croissance d'un bébé (ticks) — 48000 pour le sniffer, 24000 sinon
/// (`AgeableMob.BABY_START_AGE`, `Sniffer.setBaby`).
pub fn baby_grow_ticks(kind: MobKind) -> i32 {
    match kind {
        MobKind::Sniffer => SNIFFER_BABY_GROW_TICKS,
        _ => BABY_GROW_TICKS,
    }
}

/// Trait pertinent pour `canMate` Vanilla (même espèce déjà vérifiée par
/// [`can_mate`]) : apprivoisement, position assise, santé pleine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MateProfile {
    kind: MobKind,
    tamed: bool,
    sitting: bool,
    health_full: bool,
}

fn mate_profile(mob: &Mob) -> MateProfile {
    let (tamed, sitting) = match mob.kind {
        MobKind::Wolf | MobKind::Cat => (mob.tame, mob.sitting),
        MobKind::Camel => (true, false),
        kind if crate::entity::mob::is_horse_like(kind) => (mob.horse_tamed, false),
        _ => (true, false),
    };
    let health_full = if crate::entity::mob::is_horse_like(mob.kind) || mob.kind == MobKind::Camel {
        mob.health >= mob.max_health()
    } else {
        true
    };
    MateProfile {
        kind: mob.kind,
        tamed,
        sitting,
        health_full,
    }
}

fn profiles_can_mate(a: &MateProfile, b: &MateProfile) -> bool {
    if !can_mate(a.kind, b.kind) {
        return false;
    }
    match a.kind {
        // `Wolf.canMate` (Wolf.java:460-477) : les deux loups apprivoisés,
        // le partenaire ne doit pas être assis (`!isInSittingPose`).
        MobKind::Wolf => a.tamed && b.tamed && !a.sitting && !b.sitting,
        // `Cat.canMate` (Cat.java:324-333) : les deux chats apprivoisés.
        MobKind::Cat => a.tamed && b.tamed,
        // `AbstractHorse.canParent` (AbstractHorse.java:849-851) : apprivoisé,
        // adulte, santé pleine ; le chameau est toujours apprivoisé.
        MobKind::Horse
        | MobKind::Donkey
        | MobKind::Mule
        | MobKind::Llama
        | MobKind::TraderLlama
        | MobKind::Camel => a.tamed && b.tamed && a.health_full && b.health_full,
        _ => true,
    }
}

/// `canMate` complet (espèce + état du mob : loup/chat apprivoisés, équidés
/// apprivoisés et soignés, loup assis exclu).
pub fn can_mate_mobs(a: &Mob, b: &Mob) -> bool {
    profiles_can_mate(&mate_profile(a), &mate_profile(b))
}

/// Données parentales copiées avant mutation (héritage des variantes).
#[derive(Clone, Copy, Debug)]
struct ParentInfo {
    kind: MobKind,
    variants: super::mob::MobVariantData,
    tame: bool,
    owner: Option<[i32; 4]>,
    /// `Goat.isScreamingGoat()` (`IsScreamingGoat` NBT), hérité par
    /// `Goat.getBreedOffspring` (Goat.java:132-158).
    goat_screaming: bool,
    /// `Llama.getStrength()` (`Strength` NBT), hérité par
    /// `Llama.getBreedOffspring` (Llama.java:347-356).
    llama_strength: i32,
    /// `Animal.loveCause` (UUID du joueur qui a mis en love) : redevient la
    /// `Trusted` du renardeau (`Fox.FoxBreedGoal.breed`, Fox.java:812-825).
    love_cause: Option<[i32; 4]>,
}

impl ParentInfo {
    fn from_mob(mob: &Mob) -> Self {
        Self {
            kind: mob.kind,
            variants: mob.variants,
            tame: mob.tame,
            owner: mob.owner,
            goat_screaming: mob.goat.as_ref().is_some_and(|g| g.screaming),
            llama_strength: mob.llama_strength(),
            love_cause: mob.love_cause,
        }
    }
}

/// Mélange de deux colorants (`Sheep.getOffspringColor`,
/// Sheep.java:361-370) via les recettes Vanilla à 2 teintures
/// (`minecraft_data_json/vanilla/recipes.json`) : cyan, gris, bleu clair,
/// gris clair, lime, magenta, orange, rose, violet.
fn sheep_mix_color(
    a: crate::render::entity::variants::SheepColor,
    b: crate::render::entity::variants::SheepColor,
) -> Option<crate::render::entity::variants::SheepColor> {
    use crate::render::entity::variants::SheepColor::*;
    let pair = (a, b);
    Some(match pair {
        (Blue, Green) | (Green, Blue) => Cyan,
        (Black, White) | (White, Black) => Gray,
        (Blue, White) | (White, Blue) => LightBlue,
        (Gray, White) | (White, Gray) => LightGray,
        (Green, White) | (White, Green) => Lime,
        (Purple, Pink) | (Pink, Purple) => Magenta,
        (Red, Yellow) | (Yellow, Red) => Orange,
        (Red, White) | (White, Red) => Pink,
        (Blue, Red) | (Red, Blue) => Purple,
        _ => return None,
    })
}

fn sheep_offspring_color(
    a: crate::render::entity::variants::SheepColor,
    b: crate::render::entity::variants::SheepColor,
    rng: &mut u32,
) -> crate::render::entity::variants::SheepColor {
    if let Some(color) = sheep_mix_color(a, b) {
        return color;
    }
    if crate::entity::rand_int(rng, 2) == 0 {
        a
    } else {
        b
    }
}

/// Applique `getBreedOffspring` (héritage de variantes/confiance/collier/
/// propriétaire/force de lama) au bébé selon l'espèce. Les variantes non
/// modélisées (variante biome du lapin à la reproduction) sont documentées
/// dans l'en-tête de module.
fn inherit_offspring(
    baby: &mut Mob,
    a: &ParentInfo,
    b: &ParentInfo,
    rng: &mut u32,
    rabbit_biome: &str,
) {
    use crate::render::entity::variants::{
        AxolotlVariant, CatVariant, FoxVariant, HorseColor, HorseMarking, LlamaColor, RabbitVariant,
        SheepColor,
    };
    use crate::entity::mob::{
        GoatState, MooshroomVariant, PandaGene, GOAT_LONG_JUMP_COOLDOWN_MIN,
        GOAT_LONG_JUMP_COOLDOWN_SPAN, GOAT_RAM_COOLDOWN_MIN, GOAT_RAM_COOLDOWN_SPAN,
    };
    match baby.kind {
        MobKind::Sheep => {
            let ca = a.variants.sheep_color.unwrap_or(SheepColor::White);
            let cb = b.variants.sheep_color.unwrap_or(SheepColor::White);
            baby.variants.sheep_color = Some(sheep_offspring_color(ca, cb, rng));
            if baby.variants.sheep_sheared.is_none() {
                baby.variants.sheep_sheared = Some(false);
            }
        }
        MobKind::Cat => {
            let va = a.variants.cat.unwrap_or(CatVariant::Black);
            let vb = b.variants.cat.unwrap_or(CatVariant::Black);
            let variant = if crate::entity::rand_int(rng, 2) == 0 {
                va
            } else {
                vb
            };
            baby.variants.cat = Some(variant);
            if a.tame {
                baby.tame = true;
                baby.owner = a.owner;
            }
            if baby.tame {
                let ca = a.variants.cat_collar.unwrap_or(SheepColor::Red);
                let cb = b.variants.cat_collar.unwrap_or(SheepColor::Red);
                let collar = if crate::entity::rand_int(rng, 2) == 0 {
                    ca
                } else {
                    cb
                };
                baby.variants.cat_collar = Some(collar);
            } else {
                baby.variants.cat_collar = Some(SheepColor::Red);
            }
        }
        MobKind::Wolf => {
            if let Some(owner) = a.owner {
                baby.tame = true;
                baby.owner = Some(owner);
                baby.variants.wolf_collar = Some(SheepColor::Red);
                baby.health = baby.max_health();
            }
        }
        MobKind::Mooshroom => {
            let va = a.variants.mooshroom.unwrap_or(MooshroomVariant::Red);
            let vb = b.variants.mooshroom.unwrap_or(MooshroomVariant::Red);
            let chosen = if va == vb && crate::entity::rand_int(rng, 1024) == 0 {
                match va {
                    MooshroomVariant::Red => MooshroomVariant::Brown,
                    MooshroomVariant::Brown => MooshroomVariant::Red,
                }
            } else if crate::entity::rand_int(rng, 2) == 0 {
                va
            } else {
                vb
            };
            baby.variants.mooshroom = Some(chosen);
        }
        MobKind::Fox => {
            let va = a.variants.fox.unwrap_or(FoxVariant::Red);
            let vb = b.variants.fox.unwrap_or(FoxVariant::Red);
            let chosen = if crate::entity::rand_int(rng, 2) == 0 {
                va
            } else {
                vb
            };
            baby.variants.fox = Some(chosen);
        }
        MobKind::Rabbit => {
            let va = a.variants.rabbit.unwrap_or(RabbitVariant::Brown);
            let vb = b.variants.rabbit.unwrap_or(RabbitVariant::Brown);
            // `Rabbit.getBreedOffspring` (Rabbit.java:312-333) :
            // `getRandomRabbitVariant(level, blockPosition())` est évalué
            // **avant** `nextInt(20)` (consomme donc toujours `nextInt(100)`
            // du biome) ; à 1/20 la variante du biome est gardée, sinon
            // `nextBoolean ? partenaire : parent`.
            let biome_variant =
                crate::entity::spawn::rabbit_variant_for_biome(rabbit_biome, rng);
            let chosen = if crate::entity::rand_int(rng, 20) != 0 {
                if crate::entity::rand_int(rng, 2) == 0 {
                    vb
                } else {
                    va
                }
            } else {
                biome_variant
            };
            baby.variants.rabbit = Some(chosen);
            baby.rabbit_refresh_variant_goals();
        }
        MobKind::Panda => {
            // `Panda.setGeneFromParents` (Panda.java:596-620) : tirage des
            // gènes des parents, puis 1/32 de mutation aléatoire du gène
            // principal et 1/32 du gène caché (`Gene.getRandom`).
            let pick = |main: PandaGene, hidden: PandaGene, rng: &mut u32| {
                if crate::entity::rand_int(rng, 2) == 0 {
                    main
                } else {
                    hidden
                }
            };
            let ma = a.variants.panda_main_gene.unwrap_or(PandaGene::Normal);
            let ha = a.variants.panda_hidden_gene.unwrap_or(PandaGene::Normal);
            let mb = b.variants.panda_main_gene.unwrap_or(PandaGene::Normal);
            let hb = b.variants.panda_hidden_gene.unwrap_or(PandaGene::Normal);
            let (mut main, mut hidden) = if crate::entity::rand_int(rng, 2) == 0 {
                (
                    pick(ma, ha, rng),
                    pick(mb, hb, rng),
                )
            } else {
                (
                    pick(mb, hb, rng),
                    pick(ma, ha, rng),
                )
            };
            if crate::entity::rand_int(rng, 32) == 0 {
                main = PandaGene::get_random(rng);
            }
            if crate::entity::rand_int(rng, 32) == 0 {
                hidden = PandaGene::get_random(rng);
            }
            baby.variants.panda_main_gene = Some(main);
            baby.variants.panda_hidden_gene = Some(hidden);
        }
        MobKind::Goat => {
            // `Goat.getBreedOffspring` (Goat.java:132-158) : `initMemories`
            // (cooldowns long jump puis ram), parent choisi `nextBoolean`,
            // puis hurlante si le parent choisi l'est ou 2 % sinon.
            let st = baby.goat.get_or_insert_with(GoatState::default);
            st.long_jump_cooldown = GOAT_LONG_JUMP_COOLDOWN_MIN
                + crate::entity::rand_int(rng, GOAT_LONG_JUMP_COOLDOWN_SPAN as u32) as i32;
            st.ram_cooldown = GOAT_RAM_COOLDOWN_MIN
                + crate::entity::rand_int(rng, GOAT_RAM_COOLDOWN_SPAN as u32) as i32;
            let chosen = if crate::entity::rand_int(rng, 2) == 0 { a } else { b };
            st.screaming = chosen.goat_screaming || crate::entity::rand01(rng) < 0.02;
        }
        MobKind::Axolotl => {
            let va = a.variants.axolotl.unwrap_or(AxolotlVariant::Lucy);
            let vb = b.variants.axolotl.unwrap_or(AxolotlVariant::Lucy);
            // `Axolotl.useRareVariant` : nextInt(1200) == 0 → variante rare
            // (`getRareSpawnVariant` : seule `Blue` est non commune).
            let chosen = if crate::entity::rand_int(rng, 1200) == 0 {
                AxolotlVariant::Blue
            } else if crate::entity::rand_int(rng, 2) == 0 {
                va
            } else {
                vb
            };
            baby.variants.axolotl = Some(chosen);
        }
        MobKind::Llama | MobKind::TraderLlama => {
            // `Llama.getBreedOffspring` (Llama.java:347-356) :
            // `i = nextInt(max(strengthA, strengthB)) + 1`,
            // `nextFloat() < 0.03 → i++`, puis
            // `Variant = nextBoolean() ? this : llama1`.
            let max_strength = a.llama_strength.max(b.llama_strength).max(1);
            let mut strength =
                crate::entity::rand_int(rng, max_strength as u32) as i32 + 1;
            if crate::entity::rand01(rng)
                < crate::entity::mob::LLAMA_BREED_STRENGTH_BONUS_CHANCE
            {
                strength += 1;
            }
            baby.set_llama_strength(strength);
            let va = a.variants.llama_color.unwrap_or(LlamaColor::Creamy);
            let vb = b.variants.llama_color.unwrap_or(LlamaColor::Creamy);
            let chosen = if crate::entity::rand_int(rng, 2) == 0 {
                va
            } else {
                vb
            };
            baby.variants.llama_color = Some(chosen);
            baby.variants.llama_trader = Some(baby.kind == MobKind::TraderLlama);
        }
        MobKind::Horse => {
            // `Horse.getBreedOffspring` (Horse.java:202-239) : couleur /
            // marques choisies 4/9–4/9–1/9 (parent A, parent B, aléatoire) et
            // 2/5–2/5–1/5.
            let ca = a.variants.horse_color.unwrap_or(HorseColor::White);
            let cb = b.variants.horse_color.unwrap_or(HorseColor::White);
            let color = match crate::entity::rand_int(rng, 9) {
                0..=3 => ca,
                4..=7 => cb,
                _ => HorseColor::ALL[crate::entity::rand_int(rng, 7) as usize],
            };
            let ma = a.variants.horse_marking.unwrap_or(HorseMarking::None);
            let mb = b.variants.horse_marking.unwrap_or(HorseMarking::None);
            let marking = match crate::entity::rand_int(rng, 5) {
                0..=1 => ma,
                2..=3 => mb,
                _ => HorseMarking::ALL[crate::entity::rand_int(rng, 5) as usize],
            };
            baby.variants.horse_color = Some(color);
            baby.variants.horse_marking = Some(marking);
        }
        _ => {}
    }
    // `Hoglin.getBreedOffspring` (Hoglin.java:280-287) : tout petit hoglin
    // naît persistant (`setPersistenceRequired()`).
    if baby.kind == MobKind::Hoglin {
        baby.persistence_required = true;
    }
}

/// Pré-calcule la position du partenaire de chaque adulte en love : le plus
/// proche des espèces compatibles (`can_mate` + état Vanilla : apprivoisement,
/// assis, santé) à ≤ `MATE_RANGE`. Appelé par `App::update_mobs` avant les
/// ticks : `BreedGoal` lit `AiState::mate_pos`.
pub fn assign_mates(mobs: &mut [Mob]) {
    // Efface toujours l'ancien partenaire (comportement historique).
    for mob in mobs.iter_mut() {
        mob.ai.mate_pos = None;
    }
    // Instantané réduit aux seuls mobs éligibles (`in_love` actif) : sans
    // aucun mob en amour, on évite l'allocation et le double parcours O(n²) ;
    // l'ordre des candidats reste l'ordre d'index d'origine (ex æquo identiques).
    let eligible: Vec<(usize, MateProfile, Vector3<f32>)> = mobs
        .iter()
        .enumerate()
        .filter(|(_, m)| can_feed_love(m))
        .map(|(i, m)| (i, mate_profile(m), m.position))
        .collect();
    if eligible.len() < 2 {
        return;
    }
    for idx in 0..eligible.len() {
        let (i, profile, _) = &eligible[idx];
        let i = *i;
        let pos_i = mobs[i].position;
        let mut best: Option<Vector3<f32>> = None;
        let mut best_d2 = MATE_RANGE * MATE_RANGE;
        for (j, other_profile, pos) in &eligible {
            if *j == i || !profiles_can_mate(profile, other_profile) {
                continue;
            }
            let d2 = (*pos - pos_i).magnitude2();
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(*pos);
            }
        }
        mobs[i].ai.mate_pos = best;
    }

}

/// Résout les naissances : apparie les adultes en love assez proches (un seul
/// bébé par paire, `offspring_kind`), remet les compteurs
/// (`BREED_COOLDOWN_TICKS` = 6000), donne l'XP Vanilla `1..7` au parent
/// initiateur (`Animal.finalizeSpawnChildFromBreeding`), hérite des variantes
/// et **ajoute les bébés** à la liste (échelle 0.5, croissance
/// `baby_grow_ticks`). Retourne le nombre de bébés nés.
pub fn resolve_breeding(mobs: &mut Vec<Mob>, rng: &mut u32) -> usize {
    let mut biome_at = |_: Vector3<f32>| -> &'static str { "" };
    resolve_breeding_with_biomes(mobs, rng, &mut biome_at)
}

/// Variante de [`resolve_breeding`] fournissant le biome au point du parent
/// initiateur (pour `Rabbit.getRandomRabbitVariant`, consommé à chaque
/// naissance de lapin). Le repli `""` correspond aux biomes ordinaires (ni
/// neigeux ni désert).
pub fn resolve_breeding_with_biomes(
    mobs: &mut Vec<Mob>,
    rng: &mut u32,
    biome_at: &mut dyn FnMut(Vector3<f32>) -> &'static str,
) -> usize {
    struct Pair {
        i: usize,
        j: usize,
        kind: MobKind,
        pos: Vector3<f32>,
        xp_pos: Vector3<f32>,
        a: ParentInfo,
        b: ParentInfo,
    }
    let profiles: Vec<MateProfile> = mobs.iter().map(mate_profile).collect();
    let eligible: Vec<bool> = mobs.iter().map(can_feed_love).collect();
    let mut used = vec![false; mobs.len()];
    let mut pairs: Vec<Pair> = Vec::new();
    for i in 0..mobs.len() {
        if used[i] || !eligible[i] {
            continue;
        }
        for j in (i + 1)..mobs.len() {
            if used[j] || !eligible[j] || !profiles_can_mate(&profiles[i], &profiles[j]) {
                continue;
            }
            if (mobs[j].position - mobs[i].position).magnitude() > BREED_RANGE {
                continue;
            }
            let Some(kind) = offspring_kind(mobs[i].kind, mobs[j].kind) else {
                continue;
            };
            used[i] = true;
            used[j] = true;
            // Position du bébé : milieu des parents, à la hauteur du plus haut
            // (Vanilla : position du parent initiateur, simplification).
            let pos = Vector3::new(
                (mobs[i].position.x + mobs[j].position.x) * 0.5,
                mobs[i].position.y.max(mobs[j].position.y),
                (mobs[i].position.z + mobs[j].position.z) * 0.5,
            );
            pairs.push(Pair {
                i,
                j,
                kind,
                pos,
                xp_pos: mobs[i].position,
                a: ParentInfo::from_mob(&mobs[i]),
                b: ParentInfo::from_mob(&mobs[j]),
            });
            break;
        }
    }
    let born = pairs.len();
    for pair in &pairs {
        mobs[pair.i].in_love = 0;
        mobs[pair.j].in_love = 0;
        mobs[pair.i].breed_cooldown = BREED_COOLDOWN_TICKS;
        mobs[pair.j].breed_cooldown = BREED_COOLDOWN_TICKS;
        // `Animal.finalizeSpawnChildFromBreeding` : `broadcastEntityEvent(18)`
        // sur le parent initiateur (7 cœurs).
        mobs[pair.i].spawn_particle_event(
            crate::entity::mob::MobParticleKind::Heart,
            7,
            0.5,
        );
        // `Animal.finalizeSpawnChildFromBreeding` : orbe d'XP
        // `random.nextInt(7) + 1` à la position du parent initiateur.
        let xp = 1 + crate::entity::rand_int(rng, 7) as i32;
        crate::entity::xp_orb::spawn_xp_orbs(crate::entity::xp_orb::award(
            xp,
            pair.xp_pos,
            rng,
        ));
    }
    let mut babies = 0usize;
    for pair in &pairs {
        let parent_snapshot = advancement_mob_snapshot(&mobs[pair.i]);
        let partner_snapshot = advancement_mob_snapshot(&mobs[pair.j]);
        if pair.kind == MobKind::Frog {
            // `Frog.spawnChildFromBreeding` (Frog.java:225-228) :
            // `finalizeSpawnChildFromBreeding(level, partner, null)` puis
            // `IS_PREGNANT` sur la grenouille initiatrice ; la ponte
            // (`LAY_SPAWN` → bloc `frogspawn`) remplace le bébé direct.
            if let Some(st) = mobs[pair.i].frog.as_mut() {
                st.is_pregnant = true;
            }
            emit_advancement(crate::advancements::AdvancementTrigger::BredAnimals {
                parent: Box::new(parent_snapshot),
                partner: Box::new(partner_snapshot),
                child: None,
            });
            continue;
        }
        if pair.kind == MobKind::Sniffer {
            // `Sniffer.spawnChildFromBreeding` (Sniffer.java:315-325) : dépose
            // un item `sniffer_egg` à la position de l'initiateur, joue
            // `block.sniffer_egg.plop` (pitch `(rand − rand)·0,2 + 0,5`), aucun
            // bébé direct ; `finalizeSpawnChildFromBreeding` sans enfant.
            if let Some(item) = crate::minecraft_data::item_id_u16("sniffer_egg") {
                mobs[pair.i].ai.pending_item_drops.push(crate::entity::mob::MobItemDrop {
                    stack: ItemStack::new_item(item, 1),
                    position: pair.xp_pos,
                    velocity: Vector3::new(0.0, 0.0, 0.0),
                    meta: None,
                    pickup_delay: 0,
                });
            }
            let pitch = (crate::entity::rand01(rng) - crate::entity::rand01(rng)) * 0.2 + 0.5;
            mobs[pair.i].push_sound_event("block.sniffer_egg.plop", 1.0, pitch);
            emit_advancement(crate::advancements::AdvancementTrigger::BredAnimals {
                parent: Box::new(parent_snapshot),
                partner: Box::new(partner_snapshot),
                child: None,
            });
            continue;
        }
        if pair.kind == MobKind::Turtle {
            // `Turtle.TurtleBreedGoal.breed()` (Turtle.java:294-315) :
            // `setHasEgg(true)`, âges 6000, `resetLove()`, XP `1..7` (déjà
            // émise ci-dessus), aucun bébé direct ; la ponte (`TurtleLayEgg`)
            // dépose le bloc `turtle_egg` qui éclora.
            mobs[pair.i].turtle_set_has_egg(true);
            mobs[pair.i].set_age(6000);
            mobs[pair.j].set_age(6000);
            emit_advancement(crate::advancements::AdvancementTrigger::BredAnimals {
                parent: Box::new(parent_snapshot),
                partner: Box::new(partner_snapshot),
                child: None,
            });
            continue;
        }
        let mut baby = Mob::new_baby(pair.kind, pair.pos, rng);
        baby.baby_age = baby_grow_ticks(pair.kind);
        let rabbit_biome = if pair.kind == MobKind::Rabbit {
            biome_at(pair.xp_pos)
        } else {
            ""
        };
        inherit_offspring(&mut baby, &pair.a, &pair.b, rng, rabbit_biome);
        if pair.kind == MobKind::Fox {
            // `Fox.FoxBreedGoal.breed` (Fox.java:812-825) : le renardeau fait
            // confiance au joueur initiateur (`animal.getLoveCause()`), sinon
            // à celui du partenaire (`partner.getLoveCause()`), et aux deux
            // s'ils diffèrent.
            let cause_a = pair.a.love_cause;
            let cause_b = pair.b.love_cause;
            if let Some(uuid) = cause_a {
                baby.fox_add_trusted(uuid);
            }
            if let Some(uuid) = cause_b {
                if Some(uuid) != cause_a {
                    baby.fox_add_trusted(uuid);
                }
            }
            baby.fox_refresh_target_selector();
        }
        let child_snapshot = advancement_mob_snapshot(&baby);
        // `Animal.spawnChildFromBreeding` → `BRED_ANIMALS.trigger(player, a, b, child)`.
        emit_advancement(crate::advancements::AdvancementTrigger::BredAnimals {
            parent: Box::new(parent_snapshot),
            partner: Box::new(partner_snapshot),
            child: Some(Box::new(child_snapshot)),
        });
        mobs.push(baby);
        babies += 1;
    }
    let _ = born;
    babies
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::mob::Mob;
    use crate::entity::registry::MobKind;
    use crate::world::chunk::BLOCK_STONE;
    use crate::world::world::World;
    use cgmath::Vector3;

    fn data() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
    }

    fn item(name: &str) -> u16 {
        data();
        crate::minecraft_data::item_id_u16(name).unwrap_or_else(|| panic!("item {name}"))
    }

    fn block(name: &str) -> u16 {
        data();
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn stack_item(name: &str) -> ItemStack {
        ItemStack::new_item(item(name), 1)
    }

    fn stack_block(name: &str) -> ItemStack {
        ItemStack::new(block(name), 1)
    }

    fn flat_world() -> World {
        let mut world = World::with_seed(21);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn adult(kind: MobKind, x: f32, z: f32, rng: &mut u32) -> Mob {
        Mob::new(kind, Vector3::new(x, 300.0, z), rng)
    }

    /// Le blé est le bloc `wheat` de Prismarine (id 183) ; `is_feed_item`
    /// reconnaît aussi les autres nourritures (blocs) des reproductibles.
    #[test]
    fn ble_est_le_bloc_wheat() {
        data();
        assert_eq!(
            crate::minecraft_data::id_by_name("wheat"),
            Some(WHEAT_BLOCK_ID)
        );
        assert!(is_feed_item(WHEAT_BLOCK_ID));
        assert!(is_feed_item(block("hay_block")));
        assert!(is_feed_item(block("bamboo")));
        assert!(is_feed_item(block("dandelion")));
        assert!(!is_feed_item(0));
        assert!(!is_feed_item(crate::world::chunk::BLOCK_STONE));
        assert!(!is_feed_item(block("oak_log")));
    }

    /// Liste exacte des 24 reproductibles ; perroquet, ours polaire, stériles
    /// et monstres refusent (cf. doc de module).
    #[test]
    fn liste_exacte_des_reproductibles() {
        let expected = [
            MobKind::Axolotl,
            MobKind::Bee,
            MobKind::Camel,
            MobKind::Cat,
            MobKind::Chicken,
            MobKind::Cow,
            MobKind::Donkey,
            MobKind::Fox,
            MobKind::Frog,
            MobKind::Goat,
            MobKind::Hoglin,
            MobKind::Horse,
            MobKind::Llama,
            MobKind::Mooshroom,
            MobKind::Ocelot,
            MobKind::Panda,
            MobKind::Pig,
            MobKind::Rabbit,
            MobKind::Sheep,
            MobKind::Sniffer,
            MobKind::Strider,
            MobKind::TraderLlama,
            MobKind::Turtle,
            MobKind::Wolf,
        ];
        assert_eq!(BREEDABLE.len(), 24);
        assert_eq!(BREEDABLE, expected);
        for kind in expected {
            assert!(is_breedable(kind), "{kind:?}");
            assert!(!food_items(kind).is_empty(), "{kind:?} doit manger");
            assert!(!love_items(kind).is_empty(), "{kind:?} doit aimer un item");
        }
        // Perroquet/ours polaire (`isFood` false) malgré le drapeau du registre.
        for kind in [
            MobKind::Parrot,
            MobKind::PolarBear,
            MobKind::Mule,
            MobKind::SkeletonHorse,
            MobKind::ZombieHorse,
            MobKind::Zombie,
            MobKind::Spider,
            MobKind::Villager,
        ] {
            assert!(!is_breedable(kind), "{kind:?}");
        }
    }

    /// Table `isFood` par espèce (sources Java citées au-dessus de chaque
    /// constante) ; chaque nom existe dans les registres blocs/items.
    #[test]
    fn table_nourriture_par_espece() {
        data();
        assert_eq!(food_items(MobKind::Cow), ["wheat"].as_slice());
        assert_eq!(food_items(MobKind::Sheep), ["wheat"].as_slice());
        assert_eq!(food_items(MobKind::Goat), ["wheat"].as_slice());
        assert_eq!(food_items(MobKind::Mooshroom), ["wheat"].as_slice());
        assert_eq!(
            food_items(MobKind::Pig),
            ["carrot", "potato", "beetroot"].as_slice()
        );
        assert_eq!(
            food_items(MobKind::Chicken),
            [
                "wheat_seeds",
                "melon_seeds",
                "pumpkin_seeds",
                "beetroot_seeds",
                "torchflower_seeds",
                "pitcher_pod"
            ]
            .as_slice()
        );
        assert_eq!(
            food_items(MobKind::Rabbit),
            ["carrot", "golden_carrot", "dandelion"].as_slice()
        );
        assert_eq!(food_items(MobKind::Cat), ["cod", "salmon"].as_slice());
        assert_eq!(food_items(MobKind::Ocelot), ["cod", "salmon"].as_slice());
        assert_eq!(food_items(MobKind::Turtle), ["seagrass"].as_slice());
        assert_eq!(
            food_items(MobKind::Axolotl),
            ["tropical_fish_bucket"].as_slice()
        );
        assert_eq!(food_items(MobKind::Panda), ["bamboo"].as_slice());
        assert_eq!(food_items(MobKind::Camel), ["cactus"].as_slice());
        assert_eq!(food_items(MobKind::Frog), ["slime_ball"].as_slice());
        assert_eq!(food_items(MobKind::Hoglin), ["crimson_fungus"].as_slice());
        assert_eq!(food_items(MobKind::Strider), ["warped_fungus"].as_slice());
        assert_eq!(
            food_items(MobKind::Sniffer),
            ["torchflower_seeds"].as_slice()
        );
        assert_eq!(
            food_items(MobKind::Fox),
            ["sweet_berries", "glow_berries"].as_slice()
        );
        assert_eq!(
            food_items(MobKind::Llama),
            ["wheat", "hay_block"].as_slice()
        );
        assert_eq!(
            food_items(MobKind::TraderLlama),
            ["wheat", "hay_block"].as_slice()
        );
        assert_eq!(
            food_items(MobKind::Horse),
            [
                "wheat",
                "sugar",
                "hay_block",
                "apple",
                "golden_carrot",
                "golden_apple",
                "enchanted_golden_apple"
            ]
            .as_slice()
        );
        assert_eq!(food_items(MobKind::Donkey), food_items(MobKind::Horse));
        assert_eq!(
            food_items(MobKind::Wolf).len(),
            11,
            "11 viandes (Foods.java)"
        );
        assert_eq!(food_items(MobKind::Bee).len(), 24, "tag flowers 1.20.1");
        assert!(
            food_items(MobKind::Parrot).is_empty(),
            "Parrot.isFood → false"
        );
        assert!(
            food_items(MobKind::PolarBear).is_empty(),
            "PolarBear.isFood → false"
        );
        assert!(food_items(MobKind::Zombie).is_empty());
        // Chaque nom de la table existe (bloc posable ou item pur).
        for kind in BREEDABLE {
            for name in food_items(kind) {
                assert!(
                    crate::minecraft_data::id_by_name(name).is_some()
                        || crate::minecraft_data::item_id_u16(name).is_some(),
                    "{name} inconnu ({kind:?})"
                );
            }
        }
    }

    /// `is_food_for` résout les deux formes de pile (bloc posable / item pur),
    /// y compris le bloc `wheat` historique.
    #[test]
    fn nourriture_par_espece_blocs_et_items() {
        data();
        assert!(is_food_for(MobKind::Cow, &stack_item("wheat")));
        assert!(is_food_for(
            MobKind::Cow,
            &ItemStack::new(WHEAT_BLOCK_ID, 1)
        ));
        assert!(!is_food_for(MobKind::Pig, &stack_item("wheat")));
        assert!(is_food_for(MobKind::Pig, &stack_item("carrot")));
        assert!(is_food_for(MobKind::Chicken, &stack_item("wheat_seeds")));
        assert!(is_food_for(MobKind::Bee, &stack_block("dandelion")));
        assert!(is_food_for(MobKind::Bee, &stack_block("sunflower")));
        assert!(is_food_for(MobKind::Bee, &stack_block("cherry_leaves")));
        assert!(!is_food_for(MobKind::Bee, &stack_block("grass_block")));
        assert!(is_food_for(MobKind::Panda, &stack_block("bamboo")));
        assert!(is_food_for(MobKind::Turtle, &stack_block("seagrass")));
        assert!(is_food_for(MobKind::Horse, &stack_block("hay_block")));
        assert!(is_food_for(MobKind::Horse, &stack_item("apple")));
        assert!(is_food_for(MobKind::Wolf, &stack_item("beef")));
        assert!(
            !is_food_for(MobKind::Wolf, &stack_item("cod")),
            "le poisson n'est pas isMeat"
        );
        assert!(is_food_for(MobKind::Cat, &stack_item("cod")));
        assert!(is_food_for(MobKind::Rabbit, &stack_block("dandelion")));
        assert!(is_food_for(
            MobKind::Axolotl,
            &stack_item("tropical_fish_bucket")
        ));
        assert!(!is_food_for(MobKind::Parrot, &stack_item("wheat_seeds")));
        assert!(!is_food_for(MobKind::Cow, &ItemStack::EMPTY));
    }

    /// Mise en love : `food_items` par défaut, sous-ensemble `handleEating`
    /// pour les équidés (carotte d'or/pomme d'or ; foin pour le lama).
    #[test]
    fn mise_en_love_equides() {
        data();
        for kind in [MobKind::Horse, MobKind::Donkey] {
            assert!(is_love_item(kind, &stack_item("golden_carrot")), "{kind:?}");
            assert!(is_love_item(kind, &stack_item("golden_apple")), "{kind:?}");
            assert!(
                is_love_item(kind, &stack_item("enchanted_golden_apple")),
                "{kind:?}"
            );
            assert!(!is_love_item(kind, &stack_item("wheat")), "{kind:?}");
            assert!(!is_love_item(kind, &stack_block("hay_block")), "{kind:?}");
            assert!(
                is_food_for(kind, &stack_item("wheat")),
                "blé = isFood du cheval"
            );
        }
        assert!(is_love_item(MobKind::Llama, &stack_block("hay_block")));
        assert!(!is_love_item(MobKind::Llama, &stack_item("wheat")));
        assert!(is_food_for(MobKind::Llama, &stack_item("wheat")));
        assert!(is_love_item(MobKind::Camel, &stack_block("cactus")));
        assert!(is_love_item(MobKind::Cow, &stack_item("wheat")));
    }

    /// Refus des non-reproductibles : pas de love, pas de consommation.
    #[test]
    fn non_reproductibles_refusent() {
        data();
        let mut rng = 11u32;
        for kind in [
            MobKind::Parrot,
            MobKind::PolarBear,
            MobKind::Zombie,
            MobKind::SkeletonHorse,
            MobKind::ZombieHorse,
            MobKind::Villager,
        ] {
            let mut mob = adult(kind, 4.5, 4.5, &mut rng);
            assert!(!can_feed(&mob), "{kind:?}");
            let mut stack = stack_item("wheat");
            assert!(!feed_mob_with(&mut mob, &mut stack, false), "{kind:?}");
            assert_eq!(stack.count, 1, "pas de consommation pour {kind:?}");
            assert_eq!(mob.in_love, 0, "{kind:?}");
        }
        // La mule accepte la nourriture du cheval (`isFood` hérité) et se
        // laisse nourrir/nourrir son tempérament, mais reste stérile.
        let mut rng = 11u32;
        let mut mule = adult(MobKind::Mule, 4.5, 4.5, &mut rng);
        assert!(is_food_for(MobKind::Mule, &stack_item("golden_apple")));
        assert!(!is_breedable(MobKind::Mule));
        let mut wheat = stack_item("wheat");
        assert!(feed_mob_with(&mut mule, &mut wheat, false));
        assert!(wheat.is_empty(), "1 blé consommé");
        assert_eq!(mule.horse_temper, 3, "blé : +3 de tempérament");
        assert_eq!(mule.in_love, 0, "mule : jamais en love (stérile)");
    }

    /// Nourrissage : `Animal.setInLove` (600) + `usePlayerItem` (perte du
    /// stack), instabuild, mauvaise nourriture, pile vidée.
    #[test]
    fn nourrissage_consomme_la_pile() {
        data();
        let mut rng = 7u32;
        let mut cow = adult(MobKind::Cow, 4.5, 4.5, &mut rng);
        let mut stack = ItemStack::new_item(item("wheat"), 3);
        assert!(can_feed(&cow));
        assert!(feed_mob_with(&mut cow, &mut stack, false));
        assert_eq!(cow.in_love, LOVE_TICKS);
        assert_eq!(stack.count, 2, "1 blé consommé");
        // Déjà en love : refus, pas de consommation.
        assert!(!feed_mob_with(&mut cow, &mut stack, false));
        assert_eq!(stack.count, 2);
        assert_eq!(cow.in_love, LOVE_TICKS);
        // Créatif (instabuild) : pas de consommation.
        cow.in_love = 0;
        assert!(feed_mob_with(&mut cow, &mut stack, true));
        assert_eq!(cow.in_love, LOVE_TICKS);
        assert_eq!(stack.count, 2);
        // Dernière unité : la pile devient vide.
        cow.in_love = 0;
        let mut one = ItemStack::new_item(item("wheat"), 1);
        assert!(feed_mob_with(&mut cow, &mut one, false));
        assert!(one.is_empty());
        // Mauvaise nourriture (graines pour une vache) : refus sans perte.
        cow.in_love = 0;
        let mut seeds = ItemStack::new_item(item("wheat_seeds"), 2);
        assert!(!feed_mob_with(&mut cow, &mut seeds, false));
        assert_eq!(seeds.count, 2);
        assert_eq!(cow.in_love, 0);
        // Cheval : le blé est `isFood` mais ne met pas en love (handleEating :
        // soigne/âge/tempérament, consommé ; la mise en love exige un item
        // d'or ET l'apprivoisement).
        let mut horse = adult(MobKind::Horse, 4.5, 4.5, &mut rng);
        let mut wheat = ItemStack::new_item(item("wheat"), 1);
        assert!(feed_mob_with(&mut horse, &mut wheat, false));
        assert_eq!(horse.in_love, 0, "blé : pas de love");
        assert_eq!(horse.horse_temper, 3, "blé : +3 de tempérament");
        assert!(wheat.is_empty(), "le blé est consommé par fedFood");
        // Carotte d'or sur cheval sauvage : tempérament +5, pas de love tant
        // qu'il n'est pas apprivoisé.
        let mut wild = adult(MobKind::Horse, 4.5, 4.5, &mut rng);
        let mut gold_wild = ItemStack::new_item(item("golden_carrot"), 1);
        assert!(feed_mob_with(&mut wild, &mut gold_wild, false));
        assert_eq!(wild.horse_temper, 5);
        assert_eq!(wild.in_love, 0, "sauvage : pas de love");
        // Carotte d'or sur cheval apprivoisé : mise en love + consommation.
        horse.horse_tamed = true;
        let mut gold = ItemStack::new_item(item("golden_carrot"), 1);
        assert!(feed_mob_with(&mut horse, &mut gold, false));
        assert_eq!(horse.in_love, LOVE_TICKS);
        assert!(gold.is_empty());
    }

    /// API historique `feed_mob` (blé) : vache/mouton oui, cochon/cheval non.
    #[test]
    fn api_historique_feed_mob_au_ble() {
        let mut rng = 3u32;
        let mut cow = adult(MobKind::Cow, 4.5, 4.5, &mut rng);
        assert!(feed_mob(&mut cow));
        assert_eq!(cow.in_love, LOVE_TICKS);
        let mut sheep = adult(MobKind::Sheep, 4.5, 4.5, &mut rng);
        assert!(feed_mob(&mut sheep));
        let mut pig = adult(MobKind::Pig, 4.5, 4.5, &mut rng);
        assert!(
            !feed_mob(&mut pig),
            "le blé n'est pas la nourriture du cochon"
        );
        let mut horse = adult(MobKind::Horse, 4.5, 4.5, &mut rng);
        assert!(feed_mob(&mut horse), "le blé nourrit le cheval");
        assert_eq!(horse.in_love, 0, "mais ne le met pas en love");
        assert_eq!(horse.horse_temper, 3);
        let mut zombie = adult(MobKind::Zombie, 4.5, 4.5, &mut rng);
        assert!(!feed_mob(&mut zombie));
    }

    /// Deux adultes proches en love donnent un bébé ; les parents passent au
    /// cooldown 6000 (5 min) et le bébé est à l'échelle 0.5.
    #[test]
    fn deux_adultes_donnent_un_bebe() {
        let mut world = flat_world();
        let mut rng = 0x1234u32;
        let mut mobs = vec![
            adult(MobKind::Cow, 4.5, 4.5, &mut rng),
            adult(MobKind::Cow, 5.5, 4.5, &mut rng),
        ];
        let mut wheat0 = ItemStack::new_item(item("wheat"), 1);
        let mut wheat1 = ItemStack::new_item(item("wheat"), 1);
        assert!(feed_mob_with(&mut mobs[0], &mut wheat0, false));
        assert!(feed_mob_with(&mut mobs[1], &mut wheat1, false));
        assign_mates(&mut mobs);
        assert!(mobs[0].ai.mate_pos.is_some(), "partenaire assigné");
        let born = resolve_breeding(&mut mobs, &mut rng);
        assert_eq!(born, 1);
        assert_eq!(mobs.len(), 3);
        assert!(mobs[2].baby, "le 3e mob est un bébé");
        assert_eq!(mobs[2].kind, MobKind::Cow);
        assert!((mobs[2].position.x - 5.0).abs() < 1e-3);
        assert_eq!(mobs[0].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(mobs[1].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(BREED_COOLDOWN_TICKS, 6000, "Vanilla Animal.setAge(6000)");
        assert_eq!(mobs[0].in_love, 0);
        // Le bébé est rendu à l'échelle 0.5 (et son AABB est réduite).
        let d = mobs[2].render_data();
        assert_eq!(d.scale, 0.5);
        assert!(
            (mobs[2].aabb().max.y - mobs[2].aabb().min.y - MobKind::Cow.height() * 0.5).abs()
                < 1e-4
        );
        assert_eq!(mobs[2].baby_age, BABY_GROW_TICKS, "−24000 ticks Vanilla");
        // Le bébé ne se reproduit pas et ne peut pas entrer en love ; le
        // nourrir accélère seulement sa croissance.
        assert!(!can_feed(&mobs[2]));
        assert_eq!(
            feed_mob(&mut mobs[2]),
            true,
            "bébé : nourri → croissance"
        );
        assert_eq!(mobs[2].in_love, 0);
        assert!(mobs[2].baby_age < BABY_GROW_TICKS, "âge réduit de 10 %");
        // Un seul bébé par paire : le second appel ne fait rien.
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 0);
        // Le bébé grandit après BABY_GROW_TICKS.
        for _ in 0..BABY_GROW_TICKS {
            mobs[2].tick(&mut world, None);
        }
        assert!(!mobs[2].baby, "le bébé doit devenir adulte");
        assert_eq!(mobs[2].render_data().scale, 1.0);
    }

    /// `Sniffer.spawnChildFromBreeding` : la reproduction dépose un item
    /// `sniffer_egg` (aucun bébé direct) ; un bébé sniffer grandit en 48000
    /// ticks (`Sniffer.setBaby` = −48000).
    #[test]
    fn bebe_sniffer_double_duree() {
        let mut rng = 5u32;
        let mut mobs = vec![
            adult(MobKind::Sniffer, 4.5, 4.5, &mut rng),
            adult(MobKind::Sniffer, 5.5, 4.5, &mut rng),
        ];
        let mut seed0 = stack_item("torchflower_seeds");
        let mut seed1 = stack_item("torchflower_seeds");
        assert!(feed_mob_with(&mut mobs[0], &mut seed0, false));
        assert!(feed_mob_with(&mut mobs[1], &mut seed1, false));
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 0, "œuf item, pas de bébé");
        let drops = mobs[0].take_pending_item_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(drops[0].stack.id as u32),
            Some("sniffer_egg")
        );
        let baby = Mob::new_baby(MobKind::Sniffer, Vector3::new(0.0, 0.0, 0.0), &mut rng);
        assert_eq!(baby.baby_age, SNIFFER_BABY_GROW_TICKS);
        assert_eq!(baby_grow_ticks(MobKind::Cow), BABY_GROW_TICKS);
    }

    /// `getBreedOffspring` : même espèce sauf cheval × âne → mule ; mooshroom
    /// → mooshroom ; lama de marchand → lama de marchand (mcp_reborn).
    #[test]
    fn descendance_get_breed_offspring() {
        assert_eq!(
            offspring_kind(MobKind::Cow, MobKind::Cow),
            Some(MobKind::Cow)
        );
        assert_eq!(
            offspring_kind(MobKind::Mooshroom, MobKind::Mooshroom),
            Some(MobKind::Mooshroom)
        );
        assert_eq!(
            offspring_kind(MobKind::Horse, MobKind::Horse),
            Some(MobKind::Horse)
        );
        assert_eq!(
            offspring_kind(MobKind::Donkey, MobKind::Donkey),
            Some(MobKind::Donkey)
        );
        assert_eq!(
            offspring_kind(MobKind::Horse, MobKind::Donkey),
            Some(MobKind::Mule)
        );
        assert_eq!(
            offspring_kind(MobKind::Donkey, MobKind::Horse),
            Some(MobKind::Mule)
        );
        assert_eq!(
            offspring_kind(MobKind::Llama, MobKind::Llama),
            Some(MobKind::Llama)
        );
        assert_eq!(
            offspring_kind(MobKind::TraderLlama, MobKind::TraderLlama),
            Some(MobKind::TraderLlama)
        );
        assert_eq!(
            offspring_kind(MobKind::Llama, MobKind::TraderLlama),
            Some(MobKind::Llama)
        );
        assert_eq!(offspring_kind(MobKind::Cow, MobKind::Sheep), None);
        assert_eq!(offspring_kind(MobKind::Cow, MobKind::Pig), None);
        assert_eq!(offspring_kind(MobKind::Horse, MobKind::Cow), None);
        assert!(!can_mate(MobKind::Mule, MobKind::Mule), "mule stérile");
    }

    /// Croisement cheval × âne : une mule naît (BreedGoal, canMate croisés).
    #[test]
    fn cheval_x_ane_donne_une_mule() {
        let mut rng = 0xABCu32;
        let mut mobs = vec![
            adult(MobKind::Horse, 4.5, 4.5, &mut rng),
            adult(MobKind::Donkey, 5.5, 4.5, &mut rng),
        ];
        // Cheval et âne : `handleEating` → items d'or (le foin est du lama) ;
        // `AbstractHorse.canMate` exige des animaux apprivoisés.
        mobs[0].horse_tamed = true;
        mobs[1].horse_tamed = true;
        let mut gold = stack_item("golden_apple");
        let mut gold2 = stack_item("golden_apple");
        assert!(feed_mob_with(&mut mobs[0], &mut gold, false));
        assert!(feed_mob_with(&mut mobs[1], &mut gold2, false));
        assign_mates(&mut mobs);
        assert!(mobs[0].ai.mate_pos.is_some(), "cheval ↔ âne compatibles");
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        assert_eq!(mobs[2].kind, MobKind::Mule);
        assert!(mobs[2].baby);
        assert_eq!(mobs[0].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(mobs[1].breed_cooldown, BREED_COOLDOWN_TICKS);
    }

    /// `Frog.spawnChildFromBreeding` : la grenouille initiatrice devient
    /// `IS_PREGNANT` (aucun bébé), cooldown 6000 et XP Vanilla.
    #[test]
    fn grenouille_pondeuse_enceinte_sans_bebe() {
        data();
        crate::entity::xp_orb::clear_xp_orbs();
        let mut rng = 0x77u32;
        let mut mobs = vec![
            adult(MobKind::Frog, 4.5, 4.5, &mut rng),
            adult(MobKind::Frog, 5.5, 4.5, &mut rng),
        ];
        mobs[0].in_love = LOVE_TICKS;
        mobs[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 0, "aucun bébé direct");
        assert_eq!(mobs.len(), 2);
        assert!(mobs[0].frog.as_ref().unwrap().is_pregnant);
        assert!(!mobs[1].frog.as_ref().unwrap().is_pregnant);
        assert_eq!(mobs[0].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(mobs[0].in_love, 0);
        let xp = crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>());
        assert!((1..=7).contains(&xp), "XP Vanilla 1..7 : {xp}");
        crate::entity::xp_orb::clear_xp_orbs();
    }

    /// `Turtle.TurtleBreedGoal.breed()` et
    /// `Sniffer.spawnChildFromBreeding` : aucun bébé direct ; la tortue pose
    /// `HasEgg`, le sniffer dépose un item `sniffer_egg` avec le son
    /// `block.sniffer_egg.plop` ; XP Vanilla 1..7 émise dans les deux cas.
    #[test]
    fn tortue_et_sniffer_reproduction_par_oeuf() {
        data();
        crate::entity::xp_orb::clear_xp_orbs();
        let mut rng = 0x99u32;
        let mut turtles = vec![
            adult(MobKind::Turtle, 4.5, 4.5, &mut rng),
            adult(MobKind::Turtle, 5.5, 4.5, &mut rng),
        ];
        turtles[0].in_love = LOVE_TICKS;
        turtles[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut turtles, &mut rng), 0);
        assert_eq!(turtles.len(), 2);
        assert!(turtles[0].turtle_has_egg());
        assert!(!turtles[1].turtle_has_egg());
        assert_eq!(turtles[0].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(turtles[1].breed_cooldown, BREED_COOLDOWN_TICKS);
        assert_eq!(turtles[0].in_love, 0);
        // Une tortue porteuse d'un œuf ne peut plus retomber en love.
        let mut food = stack_block("seagrass");
        let mut porter = turtles[0].clone();
        porter.in_love = 0;
        let out = interact_with_item(&mut porter, &mut food, [1, 2, 3, 4], false);
        assert!(!out.loved, "canFallInLove exige !hasEgg");

        crate::entity::xp_orb::clear_xp_orbs();
        let mut sniffers = vec![
            adult(MobKind::Sniffer, 4.5, 4.5, &mut rng),
            adult(MobKind::Sniffer, 5.5, 4.5, &mut rng),
        ];
        sniffers[0].in_love = LOVE_TICKS;
        sniffers[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut sniffers, &mut rng), 0);
        assert_eq!(sniffers.len(), 2);
        let drops = sniffers[0].take_pending_item_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].stack.count, 1);
        assert!(drops[0].stack.item);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(drops[0].stack.id as u32),
            Some("sniffer_egg")
        );
        let sounds = sniffers[0].take_sound_events();
        assert!(sounds.iter().any(|s| s.name == "block.sniffer_egg.plop"
            && (s.pitch - 0.5).abs() <= 0.2001));
        assert_eq!(sniffers[0].in_love, 0);
        let xp = crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>());
        assert!((1..=7).contains(&xp));
        crate::entity::xp_orb::clear_xp_orbs();
    }

    /// `Tadpole.mobInteract` : `slime_ball` consommé, âge + 10 % du temps
    /// restant ; un autre item est refusé.
    #[test]
    fn tetard_nourri_au_slime_ball() {
        data();
        let mut rng = 0x88u32;
        let mut tadpole = Mob::new(MobKind::Tadpole, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        assert_eq!(tadpole.tadpole_age, 0);
        let mut ball = stack_item("slime_ball");
        let out = interact_with_item(&mut tadpole, &mut ball, [7, 0, 0, 1], false);
        assert!(out.aged && out.consumed);
        assert_eq!(out.result, InteractResult::Success);
        // 24000/20 * 0.1 = 120 s → 2400 ticks.
        assert_eq!(tadpole.tadpole_age, 2_400);
        let mut fish = stack_item("cod");
        let out2 = interact_with_item(&mut tadpole, &mut fish, [7, 0, 0, 1], false);
        assert_eq!(out2.result, InteractResult::Pass);
        assert!(!out2.changed());
        assert_eq!(fish.count, 1);
    }

    /// Cooldown : après une naissance, nourrir puis ré-apparier ne suffit pas.
    #[test]
    fn cooldown_empeche_la_reproduction() {
        let mut rng = 99u32;
        let mut mobs = vec![
            adult(MobKind::Cow, 4.5, 4.5, &mut rng),
            adult(MobKind::Cow, 5.5, 4.5, &mut rng),
        ];
        let mut w0 = stack_item("wheat");
        let mut w1 = stack_item("wheat");
        assert!(feed_mob_with(&mut mobs[0], &mut w0, false));
        assert!(feed_mob_with(&mut mobs[1], &mut w1, false));
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        // Cooldown en cours : le nourrissage est refusé.
        assert!(!feed_mob(&mut mobs[0]));
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 0);
        // Cooldown écoulé : la reproduction repart.
        for _ in 0..BREED_COOLDOWN_TICKS {
            mobs[0].breed_cooldown -= 1;
            mobs[1].breed_cooldown -= 1;
        }
        assert!(feed_mob(&mut mobs[0]) && feed_mob(&mut mobs[1]));
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
    }

    /// Espèces différentes ou distance trop grande : pas de bébé.
    #[test]
    fn especes_differentes_ou_trop_loin() {
        let mut rng = 0xABCu32;
        let mut mobs = vec![
            adult(MobKind::Cow, 4.5, 4.5, &mut rng),
            adult(MobKind::Sheep, 5.5, 4.5, &mut rng),
            adult(MobKind::Cow, 20.5, 4.5, &mut rng),
        ];
        let mut w0 = stack_item("wheat");
        let mut w1 = stack_item("wheat");
        let mut w2 = stack_item("wheat");
        assert!(feed_mob_with(&mut mobs[0], &mut w0, false));
        assert!(feed_mob_with(&mut mobs[1], &mut w1, false));
        assert!(feed_mob_with(&mut mobs[2], &mut w2, false));
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 0);
    }

    /// `assign_mates` choisit le plus proche des espèces compatibles et
    /// respecte `MATE_RANGE` (8 blocs, BreedGoal).
    #[test]
    fn assign_mates_choisit_le_plus_proche() {
        let mut rng = 3u32;
        let mut mobs = vec![
            adult(MobKind::Chicken, 4.5, 4.5, &mut rng),
            adult(MobKind::Chicken, 30.5, 4.5, &mut rng),
            adult(MobKind::Chicken, 6.5, 4.5, &mut rng),
        ];
        for m in mobs.iter_mut() {
            let mut seeds = stack_item("wheat_seeds");
            assert!(feed_mob_with(m, &mut seeds, false), "graines de blé");
        }
        assign_mates(&mut mobs);
        assert_eq!(mobs[0].ai.mate_pos, Some(Vector3::new(6.5, 300.0, 4.5)));
        assert_eq!(mobs[1].ai.mate_pos, None, "30.5 → hors MATE_RANGE (8)");
        assert_eq!(mobs[2].ai.mate_pos, Some(Vector3::new(4.5, 300.0, 4.5)));
    }

    /// `assign_mates` croise cheval ↔ âne mais pas vache ↔ mouton.
    #[test]
    fn assign_mates_especes_compatibles() {
        let mut rng = 17u32;
        let mut mobs = vec![
            adult(MobKind::Horse, 4.5, 4.5, &mut rng),
            adult(MobKind::Donkey, 5.5, 4.5, &mut rng),
            adult(MobKind::Cow, 6.5, 4.5, &mut rng),
            adult(MobKind::Sheep, 7.5, 4.5, &mut rng),
        ];
        mobs[0].horse_tamed = true;
        mobs[1].horse_tamed = true;
        let mut gold = stack_item("golden_carrot");
        let mut gold2 = stack_item("golden_apple");
        let mut wheat = ItemStack::new_item(item("wheat"), 2);
        assert!(feed_mob_with(&mut mobs[0], &mut gold, false));
        assert!(feed_mob_with(&mut mobs[1], &mut gold2, false));
        assert!(feed_mob_with(&mut mobs[2], &mut wheat, false));
        assert!(feed_mob_with(&mut mobs[3], &mut wheat, false));
        assign_mates(&mut mobs);
        assert!(mobs[0].ai.mate_pos.is_some(), "cheval voit l'âne");
        assert!(mobs[1].ai.mate_pos.is_some(), "l'âne voit le cheval");
        assert_eq!(mobs[2].ai.mate_pos, None, "la vache ne voit pas le mouton");
        assert_eq!(mobs[3].ai.mate_pos, None, "le mouton ne voit pas la vache");
    }

    fn seed_for_first_rand_int(denom: u32, want_zero: bool) -> u32 {
        for seed in 1..100_000u32 {
            let mut r = seed;
            let zero = crate::entity::rand_int(&mut r, denom) == 0;
            if zero == want_zero {
                return seed;
            }
        }
        panic!("aucune graine trouvée pour rand_int({denom})={want_zero}");
    }

    fn tamed(kind: MobKind, x: f32, z: f32, rng: &mut u32) -> Mob {
        let mut mob = adult(kind, x, z, rng);
        mob.set_age(0);
        mob
    }

    /// Nourrissage d'un bébé : `ageUp(getSpeedUpSecondsWhenFeeding)` (10 % du
    /// temps restant), `forcedAge` Vanilla, consommation 1 (hors créatif).
    #[test]
    fn bebe_nourri_reduit_age_et_consomme() {
        data();
        crate::minecraft_data::init();
        let mut rng = 3u32;
        let mut baby = Mob::new_baby(MobKind::Cow, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        assert_eq!(baby.baby_age, 24_000);
        let mut wheat = ItemStack::new_item(item("wheat"), 2);
        let out = interact_with_item(&mut baby, &mut wheat, [7, 0, 0, 1], false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed && out.aged && !out.loved);
        assert_eq!(wheat.count, 1, "1 blé consommé");
        // 24000/20 * 0.1 = 120 s = 2400 ticks retirés.
        assert_eq!(baby.baby_age, 24_000 - 2_400);
        assert_eq!(baby.forced_age, 2_400);
        assert!(baby.baby);
        assert_eq!(baby.in_love, 0);
        // Créatif : croissance mais pas de consommation.
        let mut creative = ItemStack::new_item(item("wheat"), 1);
        let out = interact_with_item(&mut baby, &mut creative, [7, 0, 0, 1], true);
        assert!(out.aged && !out.consumed);
        assert_eq!(creative.count, 1);
        assert_eq!(baby.baby_age, 21_600 - 2_160);
        // Formule Vanilla (division entière par 20 avant × 0,1).
        assert_eq!(speed_up_seconds_when_feeding(24_000), 120);
        assert_eq!(speed_up_seconds_when_feeding(100), 0);
        // Quirk Vanilla `AgeableMob.ageUp` : un `ageUp` qui atteint 0 applique
        // `forcedAge` (somme des deltas) comme âge adulte (cooldown).
        let mut direct = Mob::new_baby(MobKind::Cow, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        direct.age_up(1200, true); // 1200 s = 24000 ticks → âge 0
        assert!(!direct.baby);
        assert_eq!(direct.forced_age, 24_000);
        assert_eq!(direct.get_age(), 24_000);
        assert_eq!(direct.breed_cooldown, 24_000);
        // Nourrir un bébé sniffer réduit depuis -48000.
        let mut sniffer = Mob::new_baby(MobKind::Sniffer, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        assert_eq!(sniffer.baby_age, 48_000);
        let mut seeds = stack_item("torchflower_seeds");
        let out = interact_with_item(&mut sniffer, &mut seeds, [7, 0, 0, 1], false);
        assert!(out.aged && out.consumed);
        assert_eq!(sniffer.baby_age, 48_000 - 4_800);
    }

    /// Un bébé grandit de +1/tick en jeu (AgeableMob.aiStep), passe adulte à
    /// 0 et redevient capable de se reproduire.
    #[test]
    fn croissance_par_tick() {
        data();
        let mut world = flat_world();
        let mut rng = 9u32;
        let mut baby = Mob::new_baby(MobKind::Cow, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        baby.baby_age = 5;
        for _ in 0..4 {
            baby.tick(&mut world, None);
            assert!(baby.baby);
        }
        baby.tick(&mut world, None);
        assert!(!baby.baby);
        assert_eq!(baby.baby_age, 0);
        assert_eq!(baby.get_age(), 0);
        assert!(can_feed(&baby));
    }

    /// L'amour expire après 600 ticks sans partenaire et un coup l'annule.
    #[test]
    fn amour_expire_et_degats_l_annulent() {
        data();
        let mut world = flat_world();
        let mut rng = 4u32;
        let mut cow = adult(MobKind::Cow, 4.5, 4.5, &mut rng);
        let cause = [1, 2, 3, 4];
        let mut wheat = stack_item("wheat");
        let out = interact_with_item(&mut cow, &mut wheat, cause, false);
        assert!(out.loved);
        assert_eq!(cow.in_love, LOVE_TICKS);
        assert_eq!(cow.love_cause, Some(cause));
        for _ in 0..LOVE_TICKS {
            cow.tick(&mut world, None);
        }
        assert_eq!(cow.in_love, 0, "expiration à 600 ticks");
        assert_eq!(cow.love_cause, Some(cause), "Vanilla ne vide pas loveCause");
        // Coup : `Animal.hurt` remet inLove à 0.
        let mut wheat2 = stack_item("wheat");
        assert!(interact_with_item(&mut cow, &mut wheat2, cause, false).loved);
        assert_eq!(cow.in_love, LOVE_TICKS);
        assert!(cow.hurt(1.0));
        assert_eq!(cow.in_love, 0);
        // Mauvais item / mauvaise espèce : PASS sans consommation.
        let mut seeds = stack_item("wheat_seeds");
        let out = interact_with_item(&mut cow, &mut seeds, cause, false);
        assert_eq!(out.result, InteractResult::Pass);
        assert!(!out.changed());
        assert_eq!(seeds.count, 1);
        // Adulte en cooldown : nourriture refusée sans consommation.
        cow.breed_cooldown = 10;
        let mut wheat3 = stack_item("wheat");
        let out = interact_with_item(&mut cow, &mut wheat3, cause, false);
        assert_eq!(out.result, InteractResult::Pass);
        assert_eq!(wheat3.count, 1);
    }

    /// Accouplement : XP `1..7` au parent, cooldown 6000, variantes héritées
    /// (mouton mélange de teintures, loup/chat propriétaire, vache champignon).
    #[test]
    fn accouplement_xp_et_heritage_des_variantes() {
        data();
        use crate::render::entity::variants::{CatVariant, SheepColor};
        // Mouton rouge × blanc → rose (recette de teinture Vanilla).
        crate::entity::xp_orb::clear_xp_orbs();
        let mut rng = 0x33u32;
        let mut mobs = vec![
            adult(MobKind::Sheep, 4.5, 4.5, &mut rng),
            adult(MobKind::Sheep, 5.5, 4.5, &mut rng),
        ];
        mobs[0].variants.sheep_color = Some(SheepColor::Red);
        mobs[1].variants.sheep_color = Some(SheepColor::White);
        mobs[0].in_love = LOVE_TICKS;
        mobs[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        assert_eq!(mobs[2].variants.sheep_color, Some(SheepColor::Pink));
        let xp = crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>());
        assert!((1..=7).contains(&xp), "XP Vanilla 1..7 : {xp}");
        assert_eq!(mobs[0].breed_cooldown, 6_000);
        assert_eq!(mobs[1].breed_cooldown, 6_000);
        assert_eq!(mobs[0].in_love, 0);
        crate::entity::xp_orb::clear_xp_orbs();

        // Loups apprivoisés : le petit hérite du propriétaire du parent
        // initiateur, il est apprivoisé et a 20 PV ; le collier est rouge.
        let owner = [4, 5, 6, 7];
        let mut rng = 0x44u32;
        let mut mobs = vec![
            adult(MobKind::Wolf, 4.5, 4.5, &mut rng),
            adult(MobKind::Wolf, 5.5, 4.5, &mut rng),
        ];
        for wolf in mobs.iter_mut() {
            wolf.tame = true;
            wolf.owner = Some(owner);
            wolf.health = 20.0;
            wolf.variants.wolf_collar = Some(SheepColor::Blue);
            wolf.in_love = LOVE_TICKS;
        }
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        let pup = &mobs[2];
        assert!(pup.tame);
        assert_eq!(pup.owner, Some(owner));
        assert_eq!(pup.max_health(), 20.0);
        assert_eq!(pup.health, 20.0);
        assert_eq!(
            pup.variants.wolf_collar,
            Some(SheepColor::Red),
            "collier par défaut, pas hérité"
        );

        // Chats : robe et collier choisis parmi les parents, propriétaire du
        // parent initiateur.
        let mut rng = 0x55u32;
        let mut mobs = vec![
            adult(MobKind::Cat, 4.5, 4.5, &mut rng),
            adult(MobKind::Cat, 5.5, 4.5, &mut rng),
        ];
        mobs[0].tame = true;
        mobs[0].owner = Some(owner);
        mobs[0].variants.cat = Some(CatVariant::Ragdoll);
        mobs[0].variants.cat_collar = Some(SheepColor::Lime);
        mobs[1].tame = true;
        mobs[1].owner = Some([8, 8, 8, 8]);
        mobs[1].variants.cat = Some(CatVariant::Calico);
        mobs[1].variants.cat_collar = Some(SheepColor::Blue);
        mobs[0].in_love = LOVE_TICKS;
        mobs[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        let kitten = &mobs[2];
        assert!(kitten.tame);
        assert_eq!(kitten.owner, Some(owner));
        assert!([
            Some(CatVariant::Ragdoll),
            Some(CatVariant::Calico)
        ]
        .contains(&kitten.variants.cat));
        assert!([Some(SheepColor::Lime), Some(SheepColor::Blue)]
            .contains(&kitten.variants.cat_collar));

        // Vache champignon : variante héritée ou mutée (1/1024) parmi R/B.
        let mut rng = 0x66u32;
        let mut mobs = vec![
            adult(MobKind::Mooshroom, 4.5, 4.5, &mut rng),
            adult(MobKind::Mooshroom, 5.5, 4.5, &mut rng),
        ];
        mobs[0].variants.mooshroom = Some(crate::entity::mob::MooshroomVariant::Brown);
        mobs[1].variants.mooshroom = Some(crate::entity::mob::MooshroomVariant::Red);
        mobs[0].in_love = LOVE_TICKS;
        mobs[1].in_love = LOVE_TICKS;
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        assert!(matches!(
            mobs[2].variants.mooshroom,
            Some(crate::entity::mob::MooshroomVariant::Red)
                | Some(crate::entity::mob::MooshroomVariant::Brown)
        ));
        crate::entity::xp_orb::clear_xp_orbs();
    }

    /// Conditions `canMate` Vanilla : loup/chat apprivoisés, loup non assis,
    /// équidés apprivoisés et santé pleine.
    #[test]
    fn accouplement_exige_apprivoisement_et_sante() {
        let mut rng = 90u32;
        // Loup sauvage : refusé, même en love.
        let mut wolves = vec![
            adult(MobKind::Wolf, 4.5, 4.5, &mut rng),
            adult(MobKind::Wolf, 5.5, 4.5, &mut rng),
        ];
        for w in wolves.iter_mut() {
            w.in_love = LOVE_TICKS;
        }
        assert!(!can_mate_mobs(&wolves[0], &wolves[1]));
        assert_eq!(resolve_breeding(&mut wolves, &mut rng), 0);
        // Apprivoisés : accepté ; assis : refusé.
        for w in wolves.iter_mut() {
            w.tame = true;
            w.owner = Some([1, 1, 1, 1]);
        }
        wolves[0].sitting = true;
        assert!(!can_mate_mobs(&wolves[0], &wolves[1]));
        wolves[0].sitting = false;
        assert!(can_mate_mobs(&wolves[0], &wolves[1]));
        assert_eq!(resolve_breeding(&mut wolves, &mut rng), 1);

        // Chat sauvage : refusé ; apprivoisés : accepté.
        let mut cats = vec![
            adult(MobKind::Cat, 4.5, 4.5, &mut rng),
            adult(MobKind::Cat, 5.5, 4.5, &mut rng),
        ];
        for c in cats.iter_mut() {
            c.in_love = LOVE_TICKS;
        }
        assert_eq!(resolve_breeding(&mut cats, &mut rng), 0);
        for c in cats.iter_mut() {
            c.tame = true;
            c.owner = Some([1, 1, 1, 1]);
        }
        assert_eq!(resolve_breeding(&mut cats, &mut rng), 1);

        // Équidé : apprivoisé mais blessé → refusé ; santé pleine → accepté.
        let mut horses = vec![
            adult(MobKind::Horse, 4.5, 4.5, &mut rng),
            adult(MobKind::Horse, 5.5, 4.5, &mut rng),
        ];
        for h in horses.iter_mut() {
            h.horse_tamed = true;
            h.in_love = LOVE_TICKS;
            h.breed_cooldown = 0;
        }
        horses[1].health = horses[1].max_health() - 2.0;
        assert!(!can_mate_mobs(&horses[0], &horses[1]));
        assert_eq!(resolve_breeding(&mut horses, &mut rng), 0);
        horses[1].health = horses[1].max_health();
        assert!(can_mate_mobs(&horses[0], &horses[1]));
        assert_eq!(resolve_breeding(&mut horses, &mut rng), 1);
    }

    /// Loup : os 1/3 (déterministe via la graine du mob), consommation même
    /// en échec, propriétaire, assis, 20 PV ; loup apprivoisé soigné/nourri,
    /// collier teint, assis main vide ; os sur loup en colère → PASS.
    #[test]
    fn loup_apprivoisement_os_et_interactions() {
        data();
        crate::minecraft_data::init();
        use crate::render::entity::variants::SheepColor;
        let owner = [10, 20, 30, 40];
        let mut rng = 5u32;
        // Succès : premier `nextInt(3) == 0`.
        let mut wolf = adult(MobKind::Wolf, 4.5, 4.5, &mut rng);
        wolf.rng = seed_for_first_rand_int(3, true);
        let mut bone = stack_item("bone");
        let out = interact_with_item(&mut wolf, &mut bone, owner, false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.tamed && out.consumed);
        assert!(wolf.tame);
        assert_eq!(wolf.owner, Some(owner));
        assert!(wolf.sitting, "`setOrderedToSit(true)` au domptage");
        assert_eq!(wolf.max_health(), 20.0);
        assert_eq!(wolf.health, 20.0);
        assert_eq!(wolf.variants.wolf_collar, Some(SheepColor::Red));
        assert!(bone.is_empty());

        // Échec : os consommé, loup toujours sauvage.
        let mut wolf2 = adult(MobKind::Wolf, 4.5, 4.5, &mut rng);
        wolf2.rng = seed_for_first_rand_int(3, false);
        let mut bone2 = stack_item("bone");
        let out = interact_with_item(&mut wolf2, &mut bone2, owner, false);
        assert!(out.consumed && !out.tamed);
        assert!(!wolf2.tame);
        assert_eq!(wolf2.owner, None);
        assert!(!wolf2.sitting);
        assert_eq!(wolf2.max_health(), 8.0);
        assert!(bone2.is_empty());

        // Loup en colère : l'os ne fait rien (PASS, non consommé).
        let mut angry = adult(MobKind::Wolf, 4.5, 4.5, &mut rng);
        angry.ai.anger_ticks = 100;
        let mut bone3 = stack_item("bone");
        let out = interact_with_item(&mut angry, &mut bone3, owner, false);
        assert_eq!(out.result, InteractResult::Pass);
        assert!(!out.consumed && !out.tamed);
        assert_eq!(bone3.count, 1);

        // Loup apprivoisé : viande soigne tant que PV < max (pas de love),
        // puis met en love à PV pleins ; os main vide/possédé bascule assis.
        wolf.sitting = false;
        wolf.health = 5.0;
        let mut beef = stack_item("beef");
        let out = interact_with_item(&mut wolf, &mut beef, owner, false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed);
        assert_eq!(out.healed, 3.0);
        assert_eq!(wolf.health, 8.0);
        assert_eq!(wolf.in_love, 0);
        wolf.health = wolf.max_health();
        let mut beef2 = stack_item("beef");
        let out = interact_with_item(&mut wolf, &mut beef2, owner, false);
        assert!(out.loved && out.consumed);
        assert_eq!(wolf.in_love, LOVE_TICKS);
        // Collier : teinture par le propriétaire (consomme 1, hors créatif).
        let mut dye = stack_item("lime_dye");
        let out = interact_with_item(&mut wolf, &mut dye, owner, false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed);
        assert_eq!(wolf.variants.wolf_collar, Some(SheepColor::Lime));
        // Main vide : bascule assis (propriétaire uniquement).
        let mut empty = ItemStack::EMPTY;
        let out = interact_with_item(&mut wolf, &mut empty, owner, false);
        assert!(out.toggled_sit);
        assert!(wolf.sitting);
        let out = interact_with_item(&mut wolf, &mut empty, [9, 9, 9, 9], false);
        assert!(!out.toggled_sit, "pas le propriétaire");
        assert!(wolf.sitting);
    }

    /// Chat : poisson 1/3, son `entity.cat.eat`, soin, mise en love, assis.
    #[test]
    fn chat_apprivoisement_poisson_et_soins() {
        data();
        crate::minecraft_data::init();
        use crate::render::entity::variants::{CatVariant, SheepColor};
        let owner = [1, 1, 1, 1];
        let mut rng = 8u32;
        let mut cat = adult(MobKind::Cat, 4.5, 4.5, &mut rng);
        cat.rng = seed_for_first_rand_int(3, true);
        let mut cod = stack_item("cod");
        let out = interact_with_item(&mut cat, &mut cod, owner, false);
        assert_eq!(out.result, InteractResult::Consume);
        assert!(out.tamed && out.consumed);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.cat.eat"));
        assert!(cat.tame);
        assert_eq!(cat.owner, Some(owner));
        assert!(cat.sitting, "`setOrderedToSit(true)` au dommage");
        assert_eq!(cat.variants.cat, Some(CatVariant::Black));
        assert_eq!(cat.variants.cat_collar, Some(SheepColor::Red));
        assert!(cod.is_empty());

        let mut wild = adult(MobKind::Cat, 4.5, 4.5, &mut rng);
        wild.rng = seed_for_first_rand_int(3, false);
        let mut salmon = stack_item("salmon");
        let out = interact_with_item(&mut wild, &mut salmon, owner, false);
        assert!(out.consumed && !out.tamed);
        assert!(!wild.tame);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.cat.eat"));

        // Chat apprivoisé possédé blessé : soin par nutrition, CONSUME.
        cat.sitting = false;
        cat.health = 4.0;
        let mut cod2 = stack_item("cod");
        let out = interact_with_item(&mut cat, &mut cod2, owner, false);
        assert_eq!(out.result, InteractResult::Consume);
        assert_eq!(out.healed, 2.0);
        assert_eq!(cat.health, 6.0);
        assert!(out.consumed && !out.loved);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.cat.eat"));
        // PV pleins : super Animal → love en consommant.
        cat.health = cat.max_health();
        let mut cod3 = stack_item("cod");
        let out = interact_with_item(&mut cat, &mut cod3, owner, false);
        assert!(out.loved && out.consumed);
        assert_eq!(cat.in_love, LOVE_TICKS);
        assert!(!cat.sitting);
        // Main vide propriétaire : bascule assis (InteractionResult PASS
        // Vanilla mais effet présent).
        let mut empty = ItemStack::EMPTY;
        let out = interact_with_item(&mut cat, &mut empty, owner, false);
        assert_eq!(out.result, InteractResult::Pass);
        assert!(out.toggled_sit && out.changed());
        assert!(cat.sitting);
        // Collier (teinture) par le propriétaire.
        let mut blue = stack_item("blue_dye");
        let out = interact_with_item(&mut cat, &mut blue, owner, false);
        assert_eq!(out.result, InteractResult::Consume);
        assert_eq!(cat.variants.cat_collar, Some(SheepColor::Blue));
        assert!(blue.is_empty());
    }

    /// Ocelot : poisson cru → confiance 1/3 (`Trusting`), puis love possible ;
    /// perroquet : graines 1/10 + son eat, cookie poison/mort, assis.
    #[test]
    fn ocelot_confiance_et_perroquet() {
        data();
        crate::minecraft_data::init();
        let owner = [2, 2, 2, 2];
        let mut rng = 12u32;
        let mut ocelot = adult(MobKind::Ocelot, 4.5, 4.5, &mut rng);
        ocelot.rng = seed_for_first_rand_int(3, true);
        let mut cod = stack_item("cod");
        let out = interact_with_item(&mut ocelot, &mut cod, owner, false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed && out.tamed);
        assert!(ocelot.trusting);
        assert_eq!(ocelot.in_love, 0);
        let particles = ocelot.take_pending_particles();
        assert_eq!(particles.len(), 7, "événement 41 : 7 cœurs");
        assert!(particles
            .iter()
            .all(|p| p.kind == crate::entity::mob::MobParticleKind::Heart));
        // Échec (2/3) : événement 40, 7 fumées, ocelot reste sauvage.
        let mut rng = 13u32;
        let mut wild_ocelot = adult(MobKind::Ocelot, 4.5, 4.5, &mut rng);
        wild_ocelot.rng = (1..100_000u32)
            .find(|seed| {
                let mut r = *seed;
                crate::entity::rand_int(&mut r, OCELOT_TRUST_CHANCE) != 0
            })
            .expect("graine ocelot échec");
        let mut cod_fail = stack_item("cod");
        let out = interact_with_item(&mut wild_ocelot, &mut cod_fail, owner, false);
        assert!(out.consumed && !out.tamed);
        assert!(!wild_ocelot.trusting);
        let particles = wild_ocelot.take_pending_particles();
        assert_eq!(particles.len(), 7, "événement 40 : 7 fumées");
        assert!(particles
            .iter()
            .all(|p| p.kind == crate::entity::mob::MobParticleKind::Smoke));
        let mut cod2 = stack_item("cod");
        let out = interact_with_item(&mut ocelot, &mut cod2, owner, false);
        assert!(out.loved && out.consumed);
        assert_eq!(ocelot.in_love, LOVE_TICKS);

        // Perroquet : succès 1/10 (deux tirages pitch puis nextInt(10)).
        let seed_parrot = (1..100_000u32)
            .find(|seed| {
                let mut r = *seed;
                let _ = crate::entity::rand01(&mut r);
                let _ = crate::entity::rand01(&mut r);
                crate::entity::rand_int(&mut r, 10) == 0
            })
            .expect("graine perroquet");
        let mut parrot = adult(MobKind::Parrot, 4.5, 4.5, &mut rng);
        parrot.rng = seed_parrot;
        let mut seeds = stack_item("wheat_seeds");
        let out = interact_with_item(&mut parrot, &mut seeds, owner, false);
        assert!(out.tamed && out.consumed);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.parrot.eat"));
        assert!(parrot.tame);
        assert_eq!(parrot.owner, Some(owner));
        assert!(seeds.is_empty());

        // Échec : graine consommée, perroquet sauvage.
        let seed_fail = (1..100_000u32)
            .find(|seed| {
                let mut r = *seed;
                let _ = crate::entity::rand01(&mut r);
                let _ = crate::entity::rand01(&mut r);
                crate::entity::rand_int(&mut r, 10) != 0
            })
            .expect("graine perroquet échec");
        let mut wild = adult(MobKind::Parrot, 4.5, 4.5, &mut rng);
        wild.rng = seed_fail;
        let mut seeds2 = stack_item("wheat_seeds");
        let out = interact_with_item(&mut wild, &mut seeds2, owner, false);
        assert!(out.consumed && !out.tamed);
        assert!(!wild.tame);

        // Assis main vide (propriétaire).
        let mut empty = ItemStack::EMPTY;
        let out = interact_with_item(&mut parrot, &mut empty, owner, false);
        assert!(out.toggled_sit && out.changed());
        assert!(parrot.sitting);

        // Cookie : Poison 900 ticks + dégâts mortels, consommé.
        let mut victim = adult(MobKind::Parrot, 4.5, 4.5, &mut rng);
        let mut cookie = stack_item("cookie");
        let out = interact_with_item(&mut victim, &mut cookie, owner, false);
        assert!(out.poisoned && out.consumed);
        assert!(cookie.is_empty());
        assert_eq!(
            victim.effects.get("minecraft:poison").map(|e| e.duration),
            Some(900)
        );
        assert!(victim.is_dead(), "cookie tue le perroquet");
    }

    /// Équidés/chameau : `handleEating` (soins, tempérament, âge, love),
    /// `fedFood` consomme même sans flag, `makeMad` si non apprivoisé.
    #[test]
    fn equides_lama_chameau_nourrissage() {
        data();
        crate::minecraft_data::init();
        let owner = [3, 3, 3, 3];
        let mut rng = 14u32;
        // Cheval sauvage : blé → soin + tempérament, pas de love.
        let mut horse = adult(MobKind::Horse, 4.5, 4.5, &mut rng);
        horse.health = horse.max_health() - 5.0;
        let mut wheat = stack_item("wheat");
        let out = interact_with_item(&mut horse, &mut wheat, owner, false);
        assert!(out.consumed && out.healed > 0.0 && !out.loved);
        assert_eq!(horse.horse_temper, 3);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.horse.eat"));
        // Carotte d'or sauvage : tempérament, pas de love.
        let mut gold = stack_item("golden_carrot");
        let out = interact_with_item(&mut horse, &mut gold, owner, false);
        assert!(out.consumed && !out.loved);
        assert_eq!(horse.horse_temper, 8);
        // Apprivoisé : carotte d'or → love.
        horse.horse_tamed = true;
        let mut gold2 = stack_item("golden_carrot");
        let out = interact_with_item(&mut horse, &mut gold2, owner, false);
        assert!(out.consumed && out.loved);
        assert_eq!(horse.in_love, LOVE_TICKS);
        // Poulain : blé → ageUp(20) = +400 ticks (pas de forcedAge).
        let mut foal = Mob::new_baby(MobKind::Horse, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        let mut wheat2 = stack_item("wheat");
        let out = interact_with_item(&mut foal, &mut wheat2, owner, false);
        assert!(out.aged && !out.loved);
        assert_eq!(foal.baby_age, 24_000 - 400);
        assert_eq!(foal.forced_age, 0);
        // Cheval apprivoisé avec item non alimentaire : PASS (selle/coffre
        // gérés par l'app), sauvage non alimentaire : makeMad SUCCESS sans
        // consommation.
        let mut saddle = stack_item("saddle");
        let out = interact_with_item(&mut horse, &mut saddle, owner, false);
        assert_eq!(out.result, InteractResult::Pass);
        assert!(!out.consumed);
        let mut wild = adult(MobKind::Horse, 4.5, 4.5, &mut rng);
        let mut apple = stack_item("stick");
        let out = interact_with_item(&mut wild, &mut apple, owner, false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(!out.consumed);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.horse.angry"));

        // Lama : foin → love si apprivoisé ; blé → tempérament + soin.
        let mut llama = adult(MobKind::Llama, 4.5, 4.5, &mut rng);
        llama.horse_tamed = true;
        let mut hay = stack_block("hay_block");
        let out = interact_with_item(&mut llama, &mut hay, owner, false);
        assert!(out.loved && out.consumed);
        assert_eq!(llama.in_love, LOVE_TICKS);
        assert_eq!(llama.horse_temper, 6);
        let mut llama2 = adult(MobKind::Llama, 4.5, 4.5, &mut rng);
        llama2.health = llama2.max_health() - 1.0;
        let mut wheat3 = stack_item("wheat");
        let out = interact_with_item(&mut llama2, &mut wheat3, owner, false);
        assert!(out.consumed && !out.loved && out.healed > 0.0);
        assert_eq!(llama2.horse_temper, 3);

        // Chameau : toujours apprivoisé ; cactus → love + soin + âge bébé.
        let mut camel = adult(MobKind::Camel, 4.5, 4.5, &mut rng);
        camel.health = camel.max_health() - 4.0;
        let mut cactus = stack_block("cactus");
        let out = interact_with_item(&mut camel, &mut cactus, owner, false);
        assert!(out.consumed && out.loved && out.healed > 0.0);
        assert_eq!(camel.in_love, LOVE_TICKS);
        assert_eq!(out.sound.map(|s| s.name), Some("entity.camel.eat"));
        let mut baby_camel = Mob::new_baby(MobKind::Camel, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        let mut cactus2 = stack_block("cactus");
        let out = interact_with_item(&mut baby_camel, &mut cactus2, owner, false);
        assert!(out.aged && out.consumed && !out.loved);
        assert_eq!(baby_camel.baby_age, 24_000 - 200);
    }

    /// Mouton : teinture (`DyeItem.interactLivingEntity`) ; mauvais item pour
    /// une espèce → PASS sans mutation.
    #[test]
    fn mouton_teinture_et_interaction_invalide() {
        data();
        crate::minecraft_data::init();
        use crate::render::entity::variants::SheepColor;
        let mut rng = 15u32;
        let mut sheep = adult(MobKind::Sheep, 4.5, 4.5, &mut rng);
        let mut dye = stack_item("red_dye");
        let out = interact_with_item(&mut sheep, &mut dye, [0; 4], false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed);
        assert_eq!(sheep.variants.sheep_color, Some(SheepColor::Red));
        assert_eq!(out.sound.map(|s| s.name), Some("item.dye.use"));
        assert!(dye.is_empty());
        // Même couleur : PASS, non consommé.
        let mut dye2 = stack_item("red_dye");
        let out = interact_with_item(&mut sheep, &mut dye2, [0; 4], false);
        assert_eq!(out.result, InteractResult::Pass);
        assert_eq!(dye2.count, 1);
        // Mouton tondu : PASS (non teignable).
        sheep.variants.sheep_sheared = Some(true);
        let mut dye3 = stack_item("blue_dye");
        let out = interact_with_item(&mut sheep, &mut dye3, [0; 4], false);
        assert_eq!(out.result, InteractResult::Pass);
        assert_eq!(dye3.count, 1);
    }

    /// Capture des déclencheurs d'advancements : `tame_animal` (chat) et
    /// `bred_animals` (vache), puis application aux vrais JSON.
    #[test]
    fn capture_advancements_tame_animal_et_bred_animals() {
        data();
        // Chat apprivoisé : chercher une graine RNG où le tirage 1/3 réussit.
        let mut tamed = false;
        for candidate in 0..500u32 {
            let mut rng = 31u32;
            let mut mob = Mob::new(
                MobKind::Cat,
                Vector3::new(4.5, 300.0, 4.5),
                &mut rng,
            );
            mob.rng = candidate;
            let mut fish = stack_item("cod");
            begin_advancement_capture();
            let out = interact_with_item(&mut mob, &mut fish, [0; 4], false);
            let triggers = end_advancement_capture();
            if out.tamed {
                assert!(
                    triggers
                        .iter()
                        .any(|trigger| matches!(trigger, crate::advancements::AdvancementTrigger::TameAnimal(_))),
                    "TameAnimal capturé"
                );
                let mut progress = crate::advancements::AdvancementProgress::default();
                for trigger in &triggers {
                    progress.apply(trigger);
                }
                assert!(progress.is_done("husbandry/tame_an_animal"));
                assert!(progress
                    .criteria_done("husbandry/complete_catalogue")
                    .is_some_and(|criteria| criteria.contains("minecraft:black")));
                tamed = true;
                break;
            }
        }
        assert!(tamed, "un tirage de domptage de chat doit réussir");

        // Deux vaches en love → un veau → `BredAnimals` capturé.
        let mut rng = 77u32;
        let mut mobs = vec![
            adult(MobKind::Cow, 4.5, 4.5, &mut rng),
            adult(MobKind::Cow, 5.0, 4.5, &mut rng),
        ];
        for mob in &mut mobs {
            mob.in_love = LOVE_TICKS;
            mob.breed_cooldown = 0;
        }
        let mut breed_rng = 1234u32;
        begin_advancement_capture();
        let born = resolve_breeding(&mut mobs, &mut breed_rng);
        let triggers = end_advancement_capture();
        assert_eq!(born, 1);
        assert!(triggers
            .iter()
            .any(|trigger| matches!(trigger, crate::advancements::AdvancementTrigger::BredAnimals { .. })));
        let mut progress = crate::advancements::AdvancementProgress::default();
        for trigger in &triggers {
            progress.apply(trigger);
        }
        assert!(progress.is_done("husbandry/breed_an_animal"));
        assert!(progress
            .criteria_done("husbandry/bred_all_animals")
            .is_some_and(|criteria| criteria.contains("minecraft:cow")));
    }

    /// Héritage restant : gènes de panda (`setGeneFromParents`), chèvre
    /// hurlante (`Goat.getBreedOffspring`) et attributs associés.
    #[test]
    fn heritage_panda_et_chevre_hurlante() {
        use crate::entity::mob::{
            PandaGene, GOAT_LONG_JUMP_COOLDOWN_MIN, GOAT_RAM_COOLDOWN_MIN,
        };
        let mut rng = 0x71u32;
        // Gènes : deux parents Brown/Brown → enfant Brown ou mutation.
        let mut mobs = vec![
            adult(MobKind::Panda, 4.5, 4.5, &mut rng),
            adult(MobKind::Panda, 5.5, 4.5, &mut rng),
        ];
        for p in mobs.iter_mut() {
            p.variants.panda_main_gene = Some(PandaGene::Brown);
            p.variants.panda_hidden_gene = Some(PandaGene::Brown);
            p.in_love = LOVE_TICKS;
            p.breed_cooldown = 0;
        }
        let mut breed_rng = 9u32;
        assert_eq!(resolve_breeding(&mut mobs, &mut breed_rng), 1);
        let cub = &mobs[2];
        assert!(cub.variants.panda_main_gene.is_some());
        assert!(cub.variants.panda_hidden_gene.is_some());
        assert!(cub.panda_main_gene().is_recessive() || cub.panda_main_gene() != PandaGene::Normal);
        // Un panda faible a 10 PV, paresseux 0,07 de vitesse.
        let mut weak = adult(MobKind::Panda, 0.0, 0.0, &mut rng);
        weak.variants.panda_main_gene = Some(PandaGene::Weak);
        weak.variants.panda_hidden_gene = Some(PandaGene::Weak);
        assert_eq!(weak.panda_variant(), PandaGene::Weak);
        assert_eq!(weak.max_health(), 10.0);
        let mut lazy = adult(MobKind::Panda, 0.0, 0.0, &mut rng);
        lazy.variants.panda_main_gene = Some(PandaGene::Lazy);
        assert_eq!(lazy.panda_variant(), PandaGene::Lazy);
        assert!((lazy.movement_speed() - 0.07).abs() < 1e-6);
        // Gène récessif seul face à Normal → Normal.
        assert_eq!(
            PandaGene::variant_from_genes(PandaGene::Brown, PandaGene::Normal),
            PandaGene::Normal
        );
        assert_eq!(
            PandaGene::variant_from_genes(PandaGene::Normal, PandaGene::Brown),
            PandaGene::Normal
        );
        assert_eq!(
            PandaGene::variant_from_genes(PandaGene::Weak, PandaGene::Weak),
            PandaGene::Weak
        );

        // Chèvres : deux parents hurlants → petit hurlant, cooldowns tirés.
        let mut mobs = vec![
            adult(MobKind::Goat, 4.5, 4.5, &mut rng),
            adult(MobKind::Goat, 5.5, 4.5, &mut rng),
        ];
        for g in mobs.iter_mut() {
            if let Some(st) = g.goat.as_mut() {
                st.screaming = true;
            }
            g.in_love = LOVE_TICKS;
            g.breed_cooldown = 0;
        }
        let mut breed_rng = 11u32;
        assert_eq!(resolve_breeding(&mut mobs, &mut breed_rng), 1);
        let kid = mobs[2].goat.as_ref().expect("état chèvre");
        assert!(kid.screaming, "hurlante héritée d'un parent hurlant");
        assert!(kid.long_jump_cooldown >= GOAT_LONG_JUMP_COOLDOWN_MIN);
        assert!(kid.ram_cooldown >= GOAT_RAM_COOLDOWN_MIN);
    }

    /// Lama : `Strength` héritée (`Llama.getBreedOffspring` : 1..=max des
    /// parents, +1 avec 3 %, bornée 5) et stockage `3 × force` ; la variante
    /// suit l'ordre RNG Vanilla (force, bonus, robe).
    #[test]
    fn heritage_lama_force_et_stockage() {
        data();
        for seed in 1u32..40 {
            let mut rng = seed;
            let mut a = adult(MobKind::Llama, 4.5, 4.5, &mut rng);
            let mut b = adult(MobKind::Llama, 5.5, 4.5, &mut rng);
            a.set_llama_strength(4);
            b.set_llama_strength(2);
            a.variants.llama_color = Some(crate::render::entity::variants::LlamaColor::White);
            b.variants.llama_color = Some(crate::render::entity::variants::LlamaColor::Brown);
            for m in [&mut a, &mut b] {
                m.horse_tamed = true;
                m.in_love = LOVE_TICKS;
                m.breed_cooldown = 0;
            }
            let mut mobs = vec![a, b];
            let mut breed_rng = seed.wrapping_mul(2654435761).max(1);
            assert_eq!(resolve_breeding(&mut mobs, &mut breed_rng), 1);
            let baby = &mobs[2];
            let s = baby.llama_strength();
            assert!((1..=5).contains(&s), "force {s} hors 1..=5 (bonus borné 5)");
            assert_eq!(baby.horse_storage.len(), 3 * s as usize, "3 × force slots");
            assert_eq!(baby.llama_strength, s);
        }
        // Borne : un bonus +1 sur force 5 reste plafonné à 5.
        let mut rng = 99u32;
        let mut l = adult(MobKind::Llama, 4.5, 4.5, &mut rng);
        l.set_llama_strength(5);
        assert_eq!(l.llama_strength(), 5);
        assert_eq!(l.horse_storage.len(), 15);
        l.set_llama_strength(9);
        assert_eq!(l.llama_strength(), 5);
        l.set_llama_strength(0);
        assert_eq!(l.llama_strength(), 1);
        assert_eq!(l.horse_storage.len(), 3);
    }


    /// `Bucketable.bucketMobPickup` : seau d'eau sur poisson/axolotl/têtard →
    /// seau de mob (métadonnées `BucketTag`), entité retirée ; un seau plein ou
    /// une espèce non Bucketable reste PASS.
    #[test]
    fn capture_au_seau_des_mobs_bucketables() {
        data();
        let mut rng = 7u32;
        let mut cod = Mob::new(MobKind::Cod, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        cod.health = 2.5;
        let mut water = stack_item("water_bucket");
        let out = interact_with_item(&mut cod, &mut water, [1, 2, 3, 4], false);
        assert_eq!(out.result, InteractResult::Success);
        assert!(out.consumed == false, "createFilledResult remplace la main");
        assert!(cod.discarded, "bucketMobPickup → discard()");
        let pickup = out.bucket_pickup.expect("seau de morue");
        assert_eq!(pickup.item_name, "cod_bucket");
        let tag = pickup.meta.unwrap().bucket_tag.unwrap();
        assert_eq!(tag.health, Some(2.5));
        assert_eq!(out.sound.unwrap().name, "item.bucket.fill_fish");

        // Poisson tropical : `BucketVariantTag` empaqueté conservé.
        let mut fish = Mob::new(MobKind::TropicalFish, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        fish.variants.tropical_fish = Some(
            crate::render::entity::variants::TropicalFishVariant {
                shape: crate::render::entity::variants::TropicalFishShape::Large,
                pattern: crate::render::entity::variants::TropicalFishPattern::Dasher,
                base_color: crate::render::entity::variants::SheepColor::Purple,
                pattern_color: crate::render::entity::variants::SheepColor::Yellow,
            },
        );
        let mut water = stack_item("water_bucket");
        let out = interact_with_item(&mut fish, &mut water, [1, 2, 3, 4], false);
        let pickup = out.bucket_pickup.expect("seau tropical");
        assert_eq!(pickup.item_name, "tropical_fish_bucket");
        let packed = pickup
            .meta
            .unwrap()
            .bucket_tag
            .unwrap()
            .bucket_variant_tag
            .unwrap();
        assert_eq!(packed as u32 & 1, 1, "forme large (bit 0)");
        assert_eq!((packed >> 8) & 0x0f, 3, "BLOCKFISH (index 3)");
        assert_eq!((packed >> 16) & 0xff, 10, "pourpre");
        assert_eq!((packed >> 24) & 0xff, 4, "jaune");

        // Axolotl : variante, âge signé et cooldown de chasse.
        let mut axo = Mob::new(MobKind::Axolotl, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        axo.variants.axolotl = Some(crate::render::entity::variants::AxolotlVariant::Blue);
        axo.set_age(-2400);
        axo.axolotl.as_mut().unwrap().hunting_cooldown = 800;
        let mut water = stack_item("water_bucket");
        let out = interact_with_item(&mut axo, &mut water, [1, 2, 3, 4], false);
        let pickup = out.bucket_pickup.expect("seau axolotl");
        assert_eq!(pickup.item_name, "axolotl_bucket");
        assert_eq!(out.sound.unwrap().name, "item.bucket.fill_axolotl");
        let tag = pickup.meta.unwrap().bucket_tag.unwrap();
        assert_eq!(tag.variant, Some(4));
        assert_eq!(tag.age, Some(-2400));
        assert_eq!(tag.hunting_cooldown, Some(800));

        // Têtard : âge propre, son dédié.
        let mut tadpole = Mob::new(MobKind::Tadpole, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        tadpole.tadpole_age = 9000;
        let mut water = stack_item("water_bucket");
        let out = interact_with_item(&mut tadpole, &mut water, [1, 2, 3, 4], false);
        let pickup = out.bucket_pickup.unwrap();
        assert_eq!(pickup.item_name, "tadpole_bucket");
        assert_eq!(out.sound.unwrap().name, "item.bucket.fill_tadpole");
        assert_eq!(pickup.meta.unwrap().bucket_tag.unwrap().age, Some(9000));

        // Une espèce non Bucketable ou un autre seau reste PASS.
        let mut pig = Mob::new(MobKind::Pig, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        let mut water = stack_item("water_bucket");
        let out = interact_with_item(&mut pig, &mut water, [1, 2, 3, 4], false);
        assert!(out.bucket_pickup.is_none());
        assert_eq!(out.result, InteractResult::Pass);
        let mut cod = Mob::new(MobKind::Cod, Vector3::new(1.5, 64.0, 1.5), &mut rng);
        let mut cod_bucket = stack_item("cod_bucket");
        let out = interact_with_item(&mut cod, &mut cod_bucket, [1, 2, 3, 4], false);
        assert_eq!(out.result, InteractResult::Pass);
        assert!(!cod.discarded);
    }

    /// `Mob::apply_bucket_tag` : relâche un seau et restitue les champs.
    #[test]
    fn relache_du_seau_applique_les_tags() {
        data();
        let mut rng = 11u32;
        let mut fish = Mob::new(MobKind::TropicalFish, Vector3::new(0.5, 64.0, 0.5), &mut rng);
        fish.apply_bucket_tag(&crate::minecraft_data::BucketTag {
            health: Some(1.5),
            bucket_variant_tag: Some(0x0603_0201),
            ..Default::default()
        });
        assert!(fish.from_bucket);
        assert_eq!(fish.health, 1.5);
        assert_eq!(fish.variants.tropical_fish.unwrap().base_color,
            crate::render::entity::variants::SheepColor::LightBlue);
        let mut axo = Mob::new(MobKind::Axolotl, Vector3::new(0.5, 64.0, 0.5), &mut rng);
        axo.apply_bucket_tag(&crate::minecraft_data::BucketTag {
            age: Some(-600),
            variant: Some(2),
            hunting_cooldown: Some(300),
            ..Default::default()
        });
        assert!(axo.baby);
        assert_eq!(axo.baby_age, 600);
        assert_eq!(axo.variants.axolotl, Some(crate::render::entity::variants::AxolotlVariant::Gold));
        assert_eq!(axo.axolotl.unwrap().hunting_cooldown, 300);
    }

    /// Événements de particules Vanilla : `setInLove` et
    /// `finalizeSpawnChildFromBreeding` émettent 7 cœurs ; l'apprivoisement
    /// réussi émet 7 cœurs, l'échec 7 fumées (`TamableAnimal`/`Wolf`).
    #[test]
    fn particules_amour_apprivoisement_et_echec() {
        data();
        let mut rng = 5u32;
        let mut cow = adult(MobKind::Cow, 4.5, 4.5, &mut rng);
        set_in_love(&mut cow, Some([1, 2, 3, 4]));
        let hearts: Vec<_> = cow
            .take_pending_particles()
            .into_iter()
            .filter(|p| p.kind == crate::entity::mob::MobParticleKind::Heart)
            .collect();
        assert_eq!(hearts.len(), 7, "setInLove → 7 cœurs (événement 18)");
        assert!(hearts.iter().all(|p| (p.position.y - (cow.position.y + 0.5)).abs() < 1.0));

        // Apprivoisement réussi : `TamableAnimal.tame` → événement 7.
        let mut wolf = adult(MobKind::Wolf, 4.5, 4.5, &mut rng);
        let mut out = MobInteraction::pass();
        tame_tamable(&mut wolf, [9, 8, 7, 6], &mut out);
        assert!(out.tamed);
        let wolf_hearts = wolf
            .take_pending_particles()
            .into_iter()
            .filter(|p| p.kind == crate::entity::mob::MobParticleKind::Heart)
            .count();
        assert_eq!(wolf_hearts, 7);

        // Échec d'apprivoisement du loup : événement 6 → 7 fumées.
        let mut saw_fail = false;
        for seed in 1..=64u32 {
            let mut wolf = adult(MobKind::Wolf, 4.5, 4.5, &mut rng);
            wolf.rng = seed.wrapping_mul(0x9E37_79B9);
            let mut bone = stack_item("bone");
            let out = interact_with_item(&mut wolf, &mut bone, [1, 2, 3, 4], false);
            if !out.tamed {
                let smoke = wolf
                    .take_pending_particles()
                    .into_iter()
                    .filter(|p| p.kind == crate::entity::mob::MobParticleKind::Smoke)
                    .count();
                assert_eq!(smoke, 7, "échec de domptage → 7 fumées (seed {seed})");
                saw_fail = true;
                break;
            }
        }
        assert!(saw_fail, "au moins une graine doit échouer au domptage");

        // Reproduction : `finalizeSpawnChildFromBreeding` sur le parent initiateur.
        let mut mobs = vec![
            adult(MobKind::Cow, 4.5, 4.5, &mut rng),
            adult(MobKind::Cow, 5.5, 4.5, &mut rng),
        ];
        mobs[0].in_love = LOVE_TICKS;
        mobs[1].in_love = LOVE_TICKS;
        let _ = mobs[0].take_pending_particles();
        let _ = mobs[1].take_pending_particles();
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        let hearts0 = mobs[0]
            .take_pending_particles()
            .into_iter()
            .filter(|p| p.kind == crate::entity::mob::MobParticleKind::Heart)
            .count();
        assert_eq!(hearts0, 7, "finalizeSpawnChildFromBreeding → 7 cœurs");
    }


    /// `Axolotl.usePlayerItem` : un seau de poisson tropical tenu pour
    /// nourrir un axolotl est remplacé par un seau d'eau (adulte comme bébé,
    /// créatif compris), pas simplement décrémenté.
    #[test]
    fn axolotl_seau_poisson_tropical_devient_seau_d_eau() {
        data();
        let water_id = item("water_bucket");
        let mut rng = 33u32;
        for creative in [false, true] {
            let mut axo = adult(MobKind::Axolotl, 4.5, 4.5, &mut rng);
            let mut stack = stack_item("tropical_fish_bucket");
            let out = interact_with_item(
                &mut axo,
                &mut stack,
                [1, 2, 3, 4],
                creative,
            );
            assert_eq!(out.result, InteractResult::Success);
            assert!(out.loved, "axolotl adulte mis en love");
            assert!(out.consumed);
            assert_eq!(stack.id, water_id, "remplacé par un seau d'eau");
            assert_eq!(stack.count, 1);
            assert!(stack.item, "seau = item pur");
            assert_eq!(water_id, crate::minecraft_data::item_id_u16("water_bucket").unwrap());
        }
        // Bébé : âge accéléré et seau remplacé aussi.
        let mut baby = adult(MobKind::Axolotl, 4.5, 4.5, &mut rng);
        baby.set_age(-2400);
        let mut stack = stack_item("tropical_fish_bucket");
        let out = interact_with_item(&mut baby, &mut stack, [1, 2, 3, 4], false);
        assert!(out.aged);
        assert_eq!(stack.id, water_id);
        assert_eq!(stack.count, 1);
    }

    /// `Hoglin.mobInteract` et `Hoglin.getBreedOffspring` : un hoglin nourri
    /// et tout petit hoglin naissent persistants (`PersistenceRequired`).
    #[test]
    fn hoglin_nourri_et_petit_deviennent_persistants() {
        data();
        let mut rng = 44u32;
        let mut hog = adult(MobKind::Hoglin, 4.5, 4.5, &mut rng);
        hog.persistence_required = false;
        let mut food = stack_item("crimson_fungus");
        let out = interact_with_item(&mut hog, &mut food, [1, 2, 3, 4], false);
        assert!(out.loved && out.consumed);
        assert!(hog.persistence_required, "hoglin nourri persistant");
        // Interaction sans effet (main vide) ne pose pas la persistance.
        let mut other = adult(MobKind::Hoglin, 4.5, 4.5, &mut rng);
        other.in_love = LOVE_TICKS;
        other.persistence_required = false;
        let mut empty = ItemStack::EMPTY;
        let out = interact_with_item(&mut other, &mut empty, [1, 2, 3, 4], false);
        assert!(!out.changed());
        assert!(!other.persistence_required);

        let mut mobs = vec![
            adult(MobKind::Hoglin, 4.5, 4.5, &mut rng),
            adult(MobKind::Hoglin, 5.5, 4.5, &mut rng),
        ];
        for m in mobs.iter_mut() {
            m.in_love = LOVE_TICKS;
            m.breed_cooldown = 0;
        }
        assert_eq!(resolve_breeding(&mut mobs, &mut rng), 1);
        assert!(mobs[2].persistence_required, "bébé hoglin persistant");
    }

    /// `Rabbit.getBreedOffspring` : le tirage 1/20 garde la variante du biome
    /// du parent initiateur (`snowy_plains` → blanc/tacheté, `desert` → or) et
    /// le tirage du biome (`nextInt(100)`) est toujours consommé.
    #[test]
    fn lapin_reproduction_variante_du_biome() {
        use crate::render::entity::variants::RabbitVariant;
        data();
        for (biome_key, accept) in [
            (
                "minecraft:snowy_plains",
                (|v: RabbitVariant| matches!(v, RabbitVariant::White | RabbitVariant::WhiteSplotched))
                    as fn(RabbitVariant) -> bool,
            ),
            (
                "minecraft:desert",
                (|v: RabbitVariant| v == RabbitVariant::Gold) as fn(RabbitVariant) -> bool,
            ),
        ] {
            let mut saw_biome = false;
            for seed in 1u32..=400 {
                let mut rng = seed.wrapping_mul(2654435761).max(1);
                let mut a = adult(MobKind::Rabbit, 4.5, 4.5, &mut rng);
                let mut b = adult(MobKind::Rabbit, 5.5, 4.5, &mut rng);
                for m in [&mut a, &mut b] {
                    m.variants.rabbit = Some(RabbitVariant::Black);
                    m.in_love = LOVE_TICKS;
                    m.breed_cooldown = 0;
                }
                let pos_a = a.position;
                let mut mobs = vec![a, b];
                let mut breed_rng = seed;
                let mut queried_pos = None;
                let mut biome_at = |pos: Vector3<f32>| -> &'static str {
                    queried_pos = Some(pos);
                    biome_key
                };
                assert_eq!(
                    resolve_breeding_with_biomes(&mut mobs, &mut breed_rng, &mut biome_at),
                    1
                );
                assert_eq!(queried_pos, Some(pos_a), "biome lu au bloc du parent A");
                let variant = mobs[2].variants.rabbit.unwrap();
                if accept(variant) {
                    saw_biome = true;
                    break;
                }
            }
            assert!(saw_biome, "1/20 doit produire la variante du biome {biome_key}");
        }
    }
}
