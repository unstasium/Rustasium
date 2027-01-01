// world/block_entity/dispenser.rs — Distributeur et goutteur
// (`DispenserBlock`/`DropperBlock`/`DispenserBlockEntity`, Minecraft 1.20.1).
//
// Port de `mcp_reborn/.../block/DispenserBlock.java`, `DropperBlock.java`,
// `block/entity/DispenserBlockEntity.java`, `core/dispenser/DefaultDispenseItemBehavior.java`
// et des comportements de `core/dispenser/DispenseItemBehavior.java` :
//   · **9 slots** (`DispenserBlockEntity.CONTAINER_SIZE`) ;
//   · `getRandomSlot` : tirage pondéré de Vanilla (`nextInt(j++)` par slot non
//     vide) — le premier slot non vide a toujours la probabilité 1 ;
//   · déclenchement : signal redstone **montant** → `triggered=true` + tick
//     planifié à 4 ticks (côté `redstone::dispense`) → `dispenseFrom` ;
//   · distributeur : comportement par **item** (flèches, œufs, boules de neige,
//     seaux d'eau/lave/neige poudreuse, TNT, poudre d'os, seau vide, briquet,
//     bouteille de verre, cisailles, rayon de miel, pierre lumineuse, **œufs
//     de spawn**) ; défaut = `DefaultDispenseItemBehavior.spawnItem` (item
//     éjecté à 0.7 bloc, vélocité `triangle`) ;
//   · goutteur : toujours `DefaultDispenseItemBehavior`, sauf **insertion
//     directe** dans le conteneur devant (`HopperBlockEntity.addItem`) ;
//   · `RandomizableContainerBlockEntity` : `loot_table` optionnelle, tirée au
//     premier déclenchement (`getRandomSlot` appelle `unpackLootTable`).
//
// ── Effets différés (câblage app, documenté) ────────────────────────────────
// Les **entités d'items** produites par l'éjection sont poussées dans un
// registre de module ([`take_dispensed_items`]) ; l'app les ajoute à
// `App::items` — même patron que `block_entity::drain_campfire_drops` :
// ```ignore
// // app/containers.rs, `apply_block_entity_effects` :
// for ent in block_entity::dispenser::take_dispensed_items() {
//     self.items.push(ent);
// }
// ```
// Les **projectiles** (flèches, œufs, boules de neige) passent par le registre
// existant `entity::mob::projectile::spawn_projectile` : l'app les tick déjà
// (`App::update_projectiles`), rien à câbler.
//
// Casse du bloc : le contenu tombe par `block_entity::drop_at` (générique) —
// l'app branche les deux prédicats dans sa liste de `drop_contents`
// (`app/gameplay.rs`, à côté de `is_chest_block`/`is_barrel_block`) :
//   · ouverture de l'écran (`DispenserMenu`/`DispenserScreen`) via
//     `App::open_dispenser` (clic droit sur le bloc, 3×3 + inventaire) ;
//   · le menu ouvert fait un aller-retour par le registre au tick
//     (`App::tick_block_entity_step`), donc un hopper voisin manipule le
//     distributeur sans perte d'items ni de métadonnées.
//
// ── Comportements portés (1.20.1, vérifiés dans `DispenseItemBehavior`) ─────
//   · têtes (`CREEPER/ZOMBIE/DRAGON/PIGLIN/PLAYER_HEAD`, `SKELETON_SKULL`) et
//     armures (`ArmorItem`, élytre, bouclier) : `ArmorItem.dispenseArmor` sur
//     les **armor stands** via `pending_dispenser_armor` / `App::
//     resolve_dispenser_armor` ; la même demande est mise en file dans le
//     registre module [`take_dispenser_mob_armor`] pour les **mobs**
//     (`Mob.canTakeItem` : slot vide + `canPickUpLoot`, câblage app restant,
//     cf. écarts). Le son d'équipement `Equipable.getEquipSound()`
//     (`item.armor.equip_*`, `LivingEntity.onEquipItem`) est porté dans
//     `DispenserArmorRequest::equip_sound` (à jouer par l'app). Les
//     têtes/`OptionalDispense` gardent l'item et jouent `fail` en cas
//     d'échec ; les armures éjectent l'item en cas d'échec ;
//   · **tête de wither squelettique** : motif de base (`soul_sand`/`soul_soil`)
//     sur case vide → pose de la tête orientée (`rotation` 16 segments) puis
//     `WitherSkullBlock.checkSpawn` (motif complet 3 têtes + croix de base,
//     difficulté ≠ paisible) → wither et nettoyage du motif ;
//   · **citrouille sculptée** : motif golem de neige (2 blocs de neige sous la
//     citrouille) ou golem de fer (`~^~/###/~#~`) → pose, golem créé
//     (`IronGolem.setPlayerCreated(true)` pour le fer), nettoyage du motif ;
//     sinon repli `ArmorItem.dispenseArmor` ;
//   · **fusée de feu d'artifice** : lancée même sans NBT `Fireworks`
//     (`FireworkRocketEntity` : durée `10 × (1 + Flight) + rand(6) + rand(7)`,
//     `Flight = 0` sans tag), position `setEntityPokingOutOfBlock`, vélocité
//     `shoot(dir, 0.5, 1.0)` (direction + dispersion `triangle(0, 0.0172275)`),
//     `shotAtAngle = true`, son 1004 (`entity.firework_rocket.shoot`) ;
//   · **charge de feu** : `SmallFireball` à `getDispensePosition + 0.3 × dir`,
//     puissance `triangle(dir, 0.11485)` normalisée × 0.1, son 1018
//     (`entity.blaze.shoot`) ; (le clic joueur `FireChargeItem.useOn` allume,
//     mais le distributeur tire une boule de feu en 1.20.1) ;
//   · **flèches** : `AbstractProjectileDispenseBehavior` ; `Items.TIPPED_ARROW`
//     applique `Arrow.setEffectsFromItem` (potion de base + effets
//     personnalisés + couleur au ramassage via `Projectile::
//     apply_arrow_item`), `Items.SPECTRAL_ARROW` crée un `SpectralArrow`
//     (`ProjectileKind::SpectralArrow`, Glowing 200 ticks à l'impact) ;
//   · **bateaux** (9 essences + variantes coffre, `bamboo_chest_raft` inclus) :
//     eau devant (`d4 = 1`) ou air devant + eau dessous (`d4 = 0`), position
//     `centre + 1.25 × dir`, lacet `Direction.toYRot()` → moteur, file
//     `pending_dispenser_boats` ; sinon éjection par défaut ;
//   · **wagonnets** (7 variantes) : rail devant (`shape` ascendante → 0.6,
//     sinon 0.1) ou air devant + rail dessous (ascendant et ≠ down → −0.4,
//     sinon −0.9), position `source + 1.125 × dir`, file
//     `pending_dispenser_minecarts` ; `CustomName` de l'item copié sur
//     `Minecart::custom_name` (`hasCustomHoverName` → `setCustomName`) ;
//     sinon éjection ;
//   · **armor stand** : posé au centre du bloc devant, lacet `toYRot` → moteur,
//     file `pending_dispenser_armor_stands` ; `CustomName` copié sur
//     `ArmorStand::custom_name` (`EntityType.appendCustomNameConfig`) ;
//   · **selle, armures de cheval, tapis de lama, coffre** : demandes différées
//     `pending_dispenser_mob_equip` résolues par l'app sur `App::mobs`
//     (cheval/lama/âne/mule apprivoisés ; le prédicat `Saddleable` de Vanilla
//     exige `isTamed()`), succès = consommation, échec = éjection par défaut ;
//     les sons sont toujours `dispense` (1000) ;
//   · **cisailles sur entités `Shearable`** : mouton (déjà porté), **vache
//     champignon** (5 champignons rouge/brun, transformation en vache, son
//     `entity.mooshroom.shear`) et **golem de neige** (retire la citrouille,
//     lâche `carved_pumpkin` à y+1.7, son `entity.snow_golem.shear`) via
//     `World::pending_dispenser_shears` / `App::resolve_dispenser_shears` ;
//     la tonte du mouton met `sheep_sheared = Some(true)`, lâche 1..3 laines
//     et joue `entity.sheep.shear` ;
//   · **poudre d'os** : `growCrop` (`BonemealableBlock` : cultures/tiges, baies
//     sucrées, cacao, algue marine → algue haute, cornichon de mer
//     (`AABB`/boucle Vanilla), varech + lianes du Nether/`CaveVines`,
//     herbes/fleurs hautes, pétales roses, racines aériennes, feuilles de
//     palétuvier, bambou, terre enracinée, pousses `SaplingBlock` et
//     propagule de palétuvier (`sapling::try_bonemeal` : 45 % ou âge suspendu,
//     feature d'arbre)) puis repli `growWaterPlant`
//     (source d'eau : 128 essais d'algues marines / algue haute ; corail non
//     porté faute de tags de biome) ; succès → levelEvent 1505 = particules
//     `HappyVillager` ([`take_dispenser_particles`]) + son
//     `item.bone_meal.use` + `block.dispenser.dispense` + item consommé ;
//     échec (cible non valide, âge max, sol sans support) → `OptionalDispense`
//     succès faux : item **conservé** dans le slot et son `block.dispenser.fail`
//     (aucune éjection, contrairement à l'ancien comportement) ;
//   · **goutteur → alambic** : `DropperBlock.dispenseFrom` passe la face
//     opposée au `facing` (`getSlotsForFace` : dessus = ingrédient, dessous =
//     fioles + ingrédient, côtés = fioles + carburant) ; un refus laisse la
//     pile dans le goutteur sans éjection ; le tag `Potion` de la fiole est
//     conservé ;
//   · **boîtes de shulker** (`ShulkerBoxDispenseBehavior`) : `BlockItem.place`
//     avec `DirectionalPlaceContext` (orientation `facing` si la case dessous
//     est de l'air, sinon `up`), contenu `BlockEntityTag.Items` + nom
//     personnalisé restaurés, son de pose `block.stone.place` 1.0/0.8,
//     levelEvent 1000 + animation ; cible non remplaçable → item conservé
//     + `fail` ;
//   · **seaux de mobs** (`MobBucketItem` : poissons, poisson tropical,
//     axolotl, têtard) : `BucketItem.emptyContents` pose l'eau devant (ou
//     s'évapore dans le Nether), `checkExtraContent` fait apparaître le mob
//     au centre du bloc devant (`pending_dispenser_spawn_eggs`, même chemin
//     que les œufs de spawn) + `gameEvent(ENTITY_PLACE)` au bloc cible, son
//     dédié `item.bucket.empty_fish/_axolotl/_tadpole`, rend un seau vide ;
//   · **seaux d'eau/lave/poudreuse** : eau/lave = source posée si cible
//     remplaçable ou waterloggable, `gameEvent(FLUID_PLACE)`, sons
//     `item.bucket.empty` / `item.bucket.empty_lava` ; eau dans le Nether =
//     `block.fire.extinguish` (0.5, pitch `2.6 + (rand−rand)×0.8`) + 8
//     `LARGE_SMOKE` + seau vide ; poudreuse = bloc dans un air strict,
//     `gameEvent(FLUID_PLACE)` + `item.bucket.empty_powder_snow` (et non
//     `block.powder_snow.place` : `Items.java:892` / `SolidBucketItem`), seau
//     vide ;
//   · **seau vide** (`BucketPickup.pickupBlock`) : source d'eau/lave, bloc
//     `waterlogged=true` (bloc hôte conservé), `bubble_column`, **neige
//     poudreuse** (air + levelEvent 2001 `BlockBreak`), `gameEvent(FLUID_PICKUP)`,
//     seau plein rendu ou ajouté au conteneur (pile > 1) / éjecté en repli ;
//   · **œufs de spawn**, **bouteille de verre**, **pierre lumineuse**,
//     **briquet**, **rayon de miel**, **TNT**, **potions**, **bouteille d'XP**,
//     **potion d'eau → boue** : comportements existants inchangés ; la
//     bouteille de verre en échec suit `OptionalDispenseItemBehavior`
//     (`success=false` → 1 verre éjecté + son `fail`, 1001) ;
//   · **fusion de motifs** : `BlockPattern.find` générique (3×3×3, toutes
//     orientations `forwards`/`up`, `translateAndRotate` avec produit
//     vectoriel) pour les motifs neige/fer/wither ; le nettoyage remet les
//     cellules à l'air, marque les chunks sales et met en file
//     `levelEvent 2001` (`DispenserLevelEvent::BlockBreak`) pour chaque
//     cellule non vide ;
//   · **événements/sons** : `levelEvent 1000/1001/1002/1004/1018` passent par
//     `pending_dispenser_sounds` ; l'animation `levelEvent 2000` est mise en
//     file pour chaque comportement exécuté (distributeur, et goutteur
//     seulement en éjection ; l'insertion directe d'un goutteur n'émet ni
//     1000 ni 2000) via [`take_dispenser_level_events`] ; `DispenserBlock`
//     vide émet `GameEvent::BlockActivate` (pas le goutteur).
//
// ── Comportements non portés / écarts (documentés, aucun comportement inventé)
//   · **os sur loup** : vérifié dans `DispenseItemBehavior.bootStrap` 1.20.1 —
//     `Items.BONE` n'est **pas** enregistré (seul `Wolf.mobInteract` manuel
//     apprivoise, 1/3, ou soigne avec de la nourriture) ; le distributeur
//     éjecte donc l'os par défaut (le soin par `Wolf.mobInteract` avec un item
//     de nourriture n'est pas un comportement de distributeur) ;
//   · **BonemealableBlock à features/worldgen** : portés — azalée/fleur
//     d'azalée (`azalea_tree`, succès 45 %), champignons bruns/rouges
//     (`huge_brown/red_mushroom`, 40 %), fungus cramoisi/déformé
//     (`*_fungus_planted` cloné avec `planted=true`, 40 %, requis nylium),
//     `moss_block` (`moss_patch_bonemeal` dérivé de `moss_patch`), `grass_block`
//     (boucle 128 tentatives, herbe haute 1/10, fleur du biome 1/8 via les
//     JSON `placed_feature`/`configured_feature`, sinon `single_piece_of_grass`),
//     nyliums (`*_forest_vegetation` bonemeal 3×1, `nether_sprouts_bonemeal`,
//     1/8 `twisting_vines_bonemeal`), `glow_lichen` (`MultifaceSpreader` complet :
//     faces/`canAttachTo`/3 types de propagation et mélange de directions),
//     `small_dripleaf`/`big_dripleaf`/`big_dripleaf_stem`
//     (`placeWithRandomHeight` 2..5), `pitcher_crop` (âge 0..4, moitiés,
//     lumière/ciel, cible haute résolue sur la moitié basse). Les features
//     utilisent l'aléa positionnel déterministe de `sapling` (comme la
//     croissance des pousses) et non le `level.random` partagé ; le registre
//     de la dimension courante ne charge pas les features du Nether : repli
//     sur les registres Overworld/Nether/End pour retrouver
//     `crimson_fungus`/`*_forest_vegetation`. `biome_flower_inline` ne détecte
//     que les placed features de type `flower`/`no_bonemeal_flower` directs
//     (pas les fleurs imbriquées dans un `random_selector`) ;
//   · **growWaterPlant** : corail porté (`PRODUCES_CORALS_FROM_BONEMEAL` =
//     `minecraft:warm_ocean` via `environment::biome_at`, tirage 1/4 dans
//     `#underwater_bonemeals` = `seagrass` + `#corals` + `#wall_corals`,
//     réorientation 4× des wall fans, `canSurvive` par type) ;
//   · **seaux de mobs** : le distributeur relit `ItemMeta::bucket_tag`
//     (`BucketVariantTag`, `Health`, `Age`, `HuntingCooldown`, drapeaux
//     `NoAI`/`Silent`/`NoGravity`/`Glowing`/`Invulnerable`) via
//     `Mob::apply_bucket_tag`, marque `from_bucket` (`MobBucketItem.spawn`
//     → `setFromBucket(true)`) et réapplique le nom personnalisé
//     (`appendCustomNameConfig`), comme l'utilisation manuelle du seau
//     (`App::use_mob_bucket`) ; les œufs de spawn reprennent aussi le nom
//     personnalisé de la pile (`EntityType.spawn(level, stack, …)` →
//     `appendCustomNameConfig`) ; `pending_dispenser_spawn_eggs` fait jouer un
//     son d'ambiance par l'app (comme `EntityType.create` →
//     `Mob.playAmbientSound`, donc conforme au spawn Vanilla) ;
//   · **équipement d'armure sur mobs** : porté (`App::resolve_dispenser_armor`
//     résout armor stands puis `Mob.canTakeItem` : emplacement vide +
//     `canPickUpLoot`, surcharges `Panda`/`Fox`/`Dolphin` main principale
//     seulement et `Allay` faux) avec `setDropChance(slot, 2.0)`,
//     `setPersistenceRequired()` et son `request.equip_sound` ; les tirages
//     aléatoires de `canPickUpLoot` des zombies/squelettes au `finalizeSpawn`
//     ne sont pas modélisés (`can_pick_up_loot` vrai pour pilleur, piglins,
//     villageois, renard, dauphin et panda adulte) ; `firstTick` de
//     `LivingEntity.onEquipItem` non modélisé (le son d'équipement est joué) ;
//   · **sellage** : la branche `SADDLE` accepte toute entité `Saddleable`
//     (`isSaddleable() && !isSaddled()`) dans le bloc devant — cochon,
//     strider, chameau et équidés apprivoisés — via
//     `Mob::is_saddleable`/`is_saddled`/`equip_saddle` ; les sons
//     `entity.pig.saddle`/`entity.strider.saddle` (volume 0,5, pitch 1,0)
//     sont émis par l'app (`resolve_dispenser_mob_equip`), les équidés
//     gardant leur son différé côté tick ; harnais de cheval/lama :
//     inexistant en 1.20.1 (ajouté plus tard) ;
//   · **noms personnalisés** : `ArmorStand::custom_name` et
//     `Minecart::custom_name` sont persistés (`saves.rs`), lus/écrits en NBT
//     Java (`armor_stand_nbt`/`armor_stand_from_java`) et affichés au HUD
//     (étiquette du stand) ; `EntityTag` NBT d'un œuf de spawn (surtype `id`,
//     nom, drapeaux, âge…) est appliqué par le distributeur
//     (`apply_entity_tag_to_mob`) et les noms des mobs issus de seaux/œufs
//     sont posés (`setCustomName`). Les wagonnets ne lisent pas d'`EntityTag`
//     à la pose (Vanilla `MinecartItem.useOn` ne transmet que le nom) ;
//   · **particules/événements différés** : [`take_dispenser_particles`] et
//     [`take_dispenser_level_events`] doivent être drainés par l'app
//     (`ParticleSystem`/audio) ; l'aléa visuel est local (Box-Muller au lieu
//     de `MarsagliaPolarGaussian`, graine dérivée de la position) et la
//     hauteur de forme de `addGrowthParticles` est approximée par la boîte de
//     collision ; `levelEvent 2005` n'est émis en 1.20.1 que par `Bee`/
//     `TurtleEgg` (pas par le distributeur) ; la tonte par cisailles
//     n'émet pas l'événement `EXPLOSION` client ;
//   · **blocs non liquides remplacés par un seau** : `BucketItem.emptyContents`
//     `destroyBlock(pos, true)` émet bien le butin (`pending_piston_drops` →
//     `spawn_drops_state`) et l'événement 2001 (`BlockBreak`) comme Vanilla ;
//     `SimpleWaterloggedBlock.pickupBlock` vérifie `canSurvive` après
//     `waterlogged=false` : aucun bloc `SimpleWaterloggedBlock` 1.20.1 ne fait
//     dépendre `canSurvive` de `waterlogged`, l'écart est donc sans effet ;
//   · **tonte manuelle par le joueur** (cisailles en main, hors distributeur) :
//     portée par `App::try_shear_nearest_sheep` (mouton, vache champignon,
//     golem de neige) ; les catégories audio du distributeur restent `Blocks`
//     uniformes (la tonte manuelle joue en `PLAYERS`).
//   · **effet de la vache champignon brune** (`EffectId`/`EffectDuration`
//     NBT) : lu/écrit, persisté et utilisé par le bol (`suspicious_stew`) ;
//     le distributeur ne donne pas de fleur (comportement Vanilla : aucune
//     entrée `MushroomCow` dans `DispenseItemBehavior`).
use cgmath::{InnerSpace, Vector3};

use crate::entity::mob::projectile::{self, ProjectileKind};
use crate::entity::registry::MobKind;
use crate::entity::{rand01, rand_int, ItemEntity};
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::redstone::Dir;
use crate::render::entity::variants::{HorseArmor, SheepColor};
use crate::world::block::{block_of_state, default_state, is_air_state, property};
use crate::world::fluid::{
    fluid_of_state, fluid_of_state_or_waterlogged, fluid_source_state, state_amount,
    state_is_source, FluidKind,
};
use std::rc::Rc;

use crate::world::gen::dimension::Dimension;
use crate::world::gen::feature::{
    ConfiguredFeature, InlineFeature, NetherForestVegetationConfig, SimpleBlockConfig,
    TwistingVinesConfig,
};
use crate::world::gen::state_provider::BlockStateProvider;
use crate::world::gen::value_providers::IntProvider;
use crate::world::tick::chunk_key_of;
use crate::world::vehicle::{Boat, BoatKind, Minecart, MinecartKind};
use crate::world::world::{ChunkKey, World};

use super::{BlockEntity, Pos};

/// Slots d'un distributeur/goutteur (`DispenserBlockEntity.CONTAINER_SIZE`).
pub const DISPENSER_SLOTS: usize = 9;

/// Id Prismarine de `minecraft:dispenser` (`None` si les données ne sont pas
/// chargées — aucun repli numérique inventé).
pub fn dispenser_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("dispenser")
}

/// Id Prismarine de `minecraft:dropper`.
pub fn dropper_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("dropper")
}

/// Vrai si l'id de bloc est un distributeur (comparaison par nom Prismarine).
pub fn is_dispenser_block(id: u16) -> bool {
    id != 0 && crate::minecraft_data::block_name(id) == "dispenser"
}

/// Vrai si l'id de bloc est un goutteur.
pub fn is_dropper_block(id: u16) -> bool {
    id != 0 && crate::minecraft_data::block_name(id) == "dropper"
}

/// État d'un distributeur/goutteur : 9 slots + `dropper` (le même
/// `DispenserBlockEntity` sert les deux blocs, `DropperBlockEntity` en dérive)
/// + table de butin en attente (`RandomizableContainerBlockEntity.lootTable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispenserState {
    pub slots: [ItemStack; DISPENSER_SLOTS],
    /// Bloc **goutteur** : comportement par défaut uniquement.
    pub dropper: bool,
    /// Index **stable** de la table (`minecraft_data::loot`), tirée au premier
    /// déclenchement (`getRandomSlot` → `unpackLootTable`) puis effacée.
    pub loot_table: Option<u16>,
    /// `RandomizableContainerBlockEntity.lootTableSeed` : graine du tirage
    /// (`0` = RNG du monde ; non nulle → RNG dérivé déterministe, comme
    /// `LootTable.getRandomItems(..., seed)`).
    pub loot_table_seed: i64,
}

impl Default for DispenserState {
    fn default() -> Self {
        Self::new(false)
    }
}

impl DispenserState {
    /// Distributeur/goutteur vide.
    pub fn new(dropper: bool) -> Self {
        Self {
            slots: [ItemStack::EMPTY; DISPENSER_SLOTS],
            dropper,
            loot_table: None,
            loot_table_seed: 0,
        }
    }

    /// Tous les slots sont vides (`Container.isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// Vide les 9 slots et retourne les piles non vides (drop à la casse).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        for slot in self.slots.iter_mut() {
            if !slot.is_empty() {
                out.push(*slot);
                *slot = ItemStack::EMPTY;
            }
        }
        out
    }

    /// `DispenserBlockEntity` n'a pas de `serverTick` : no-op documenté.
    pub fn tick(&mut self) {}

    /// `RandomizableContainerBlockEntity.unpackLootTable` : tire la table si
    /// elle est en attente et le conteneur vide, puis l'efface (une seule
    /// fois, même si le tirage ne remplit rien). Même logique que
    /// [`super::BarrelState::unpack_loot`].
    pub fn unpack_loot(&mut self, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck(0.0, rng)
    }

    /// Variante avec la chance du joueur (`RandomizableContainerBlockEntity.
    /// unpackLootTable` : `withLuck(player.getLuck())`).
    pub fn unpack_loot_with_luck(&mut self, luck: f32, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck_at(None, luck, rng)
    }

    /// Variante avec position du block entity : les métadonnées produites par
    /// la table de butin (`ItemMeta` : enchantements, nom, potion, ragoût,
    /// instrument, fumage…) sont écrites dans la table latérale `pos`.
    pub fn unpack_loot_with_luck_at(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
    ) -> bool {
        self.unpack_loot_with_luck_at_resolved(pos, luck, rng, None)
    }

    /// Variante complète : `resolver` résout `exploration_map` (monde + cartes).
    pub fn unpack_loot_with_luck_at_resolved(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
        resolver: Option<&crate::minecraft_data::loot::ExplorationMapResolver<'_>>,
    ) -> bool {
        let Some(index) = self.loot_table.take() else {
            return false;
        };
        if !self.is_empty() {
            return false;
        }
        let seed = self.loot_table_seed;
        self.loot_table_seed = 0;
        let mut ctx = crate::minecraft_data::loot::LootContext::bare()
            .with_luck(luck)
            .with_meta_functions();
        if let Some(resolver) = resolver {
            ctx = ctx.with_exploration_map(resolver);
        }
        // `withOptionalRandomSeed(seed)` : une graine non nulle crée un RNG
        // dédié sans consommer celui du monde ; 0 garde le RNG ambiant.
        let mut local = if seed != 0 {
            crate::world::block_entity::brushable::seed_to_rng(seed)
        } else {
            *rng
        };
        let drops = crate::minecraft_data::loot::roll_drops_index(index, &ctx, &mut local);
        let metas = crate::minecraft_data::loot::fill_slots_drops(&mut self.slots, drops, &mut local);
        if seed == 0 {
            *rng = local;
        }
        if let Some(pos) = pos {
            crate::container::store_block_entity_meta(pos, metas);
        }
        true
    }

    /// Répartit des piles dans les 9 slots (`LootTable.fill` simplifié, mêmes
    /// règles que `BarrelState::fill`).
    pub fn fill(&mut self, stacks: Vec<ItemStack>) {
        for stack in stacks {
            if stack.is_empty() {
                continue;
            }
            let mut remaining = stack.count as u32;
            for slot in self.slots.iter_mut() {
                if remaining == 0 {
                    break;
                }
                if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    slot.count += moved as u8;
                    remaining -= moved;
                }
            }
            let mut stack = stack;
            while remaining > 0 {
                let Some(i) = self.slots.iter().position(|s| s.is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                stack.count = moved as u8;
                self.slots[i] = stack;
                remaining -= moved;
            }
        }
    }

    /// `DispenserBlockEntity.addItem` (utilisé par la bouteille de verre) :
    /// empile sur une pile du même item puis remplit le premier slot vide.
    /// Retourne l'index du slot, sinon `None` (conteneur plein).
    pub fn add_item(&mut self, stack: ItemStack) -> Option<usize> {
        if stack.is_empty() {
            return None;
        }
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                slot.count += 1;
                return Some(i);
            }
        }
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_empty() {
                *slot = ItemStack { count: 1, ..stack };
                return Some(i);
            }
        }
        None
    }

    /// `DispenserBlockEntity.getRandomSlot` : tirage pondéré sur les slots non
    /// vides (`nextInt(j++) == 0`, `j` n'avançant que pour les slots non
    /// vides — court-circuit Java), `None` si le conteneur est vide.
    pub fn random_slot(&self, rng: &mut u32) -> Option<usize> {
        let mut chosen = None;
        let mut weight = 1u32;
        for (i, slot) in self.slots.iter().enumerate() {
            if !slot.is_empty() {
                if rand_int(rng, weight) == 0 {
                    chosen = Some(i);
                }
                weight += 1;
            }
        }
        chosen
    }
}

// ─────────────────────── Effets différés (items éjectés) ─────────────────────

thread_local! {
    /// Entités d'items produites par les éjections, en attente d'être ajoutées
    /// à `App::items` (cf. l'en-tête du module : câblage documenté).
    static DISPENSED_ITEMS: std::cell::RefCell<Vec<ItemEntity>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Retire les entités d'items éjectées depuis le dernier appel (l'app les
/// pousse dans `App::items`).
pub fn take_dispensed_items() -> Vec<ItemEntity> {
    DISPENSED_ITEMS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide le registre (tests, changement de monde).
pub fn clear_dispensed_items() {
    DISPENSED_ITEMS.with(|slot| slot.borrow_mut().clear());
}

/// Nombre d'items éjectés en attente (tests).
pub fn dispensed_item_count() -> usize {
    DISPENSED_ITEMS.with(|slot| slot.borrow().len())
}

// ─────────────── Effets différés (particules, levelEvent, équipement) ──────

/// Particule émise par un distributeur (`BoneMealItem.addGrowthParticles`,
/// `BucketItem.emptyContents` en Nether). Le moteur n'a pas de `Level.addParticle`
/// côté monde : les particules sont mises en file dans un registre de module
/// ([`take_dispenser_particles`]) que l'app branche sur son `ParticleSystem`
/// (même patron que [`take_dispensed_items`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispenserParticleKind {
    /// `ParticleTypes.HAPPY_VILLAGER` (poudre d'os, event 1505).
    HappyVillager,
    /// `ParticleTypes.LARGE_SMOKE` (eau évaporée dans le Nether).
    LargeSmoke,
}

/// Particule en attente : type, position monde et vélocité (blocs/tick).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DispenserParticle {
    pub kind: DispenserParticleKind,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

/// Événement de niveau Vanilla émis par un distributeur/goutteur mais qui n'a
/// pas de canal générique dans le moteur (pas de `ServerLevel.levelEvent`) :
/// mis en file ici pour que l'app crée les particules/sons correspondants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispenserLevelEvent {
    /// `levelEvent(2000, pos, facing.get3DDataValue())` : animation de fumée
    /// du distributeur (`DefaultDispenseItemBehavior.playAnimation`) —
    /// 10 particules `SMOKE` autour de `centre + 0.6 × facing`.
    DispenserAnimation { pos: Pos, facing: Dir },
    /// `levelEvent(2001, pos, Block.getId(state))` : casse d'un bloc
    /// (`PowderSnowBlock.pickupBlock`, `CarvedPumpkinBlock/WitherSkullBlock.
    /// clearPatternBlocks`) — particules de destruction + son de casse du
    /// `SoundType` (`(volume + 1) / 2`, `pitch × 0.8`).
    BlockBreak { pos: Pos, state: u16 },
    /// `levelEvent(1504, tip, 0)` : `PointedDripstoneBlock.spawnDripParticle`
    /// — goutte suspendue `DRIPPING_DRIPSTONE_WATER`/`_LAVA` à la pointe de la
    /// stalactite (position `(x+0.5, y+0.25, z+0.5)`).
    DripstoneDrip { pos: Pos, lava: bool },
    /// `levelEvent(1045, pos, 0)` : atterrissage d'une stalactite qui se
    /// brise (`PointedDripstoneBlock.onBrokenAfterFall`, son local volume 2.0).
    PointedDripstoneLand { pos: Pos },
    /// `levelEvent(1046/1047, pos, 0)` : goutte de lave/eau tombée dans un
    /// chaudron (`CauldronBlock`/`LayeredCauldronBlock.receiveStalactiteDrip`,
    /// son local volume 2.0).
    CauldronDrip { pos: Pos, lava: bool },
    /// `levelEvent(2009, pos, 0)` : éponge mouillée séchée en dimension
    /// ultra-chaude (`WetSpongeBlock.onPlace`) — 8 particules `CLOUD` à
    /// `(x + rand, y + 1,2, z + rand)`.
    WetSpongeDry { pos: Pos },
}

thread_local! {
    static DISPENSER_PARTICLES: std::cell::RefCell<Vec<DispenserParticle>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static DISPENSER_LEVEL_EVENTS: std::cell::RefCell<Vec<DispenserLevelEvent>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Demandes d'équipement d'armure/tête sur les **mobs** (`App::mobs`) :
    /// le module ne voit pas les mobs, l'app doit les résoudre (cf. en-tête).
    static DISPENSER_MOB_ARMOR: std::cell::RefCell<Vec<DispenserArmorRequest>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Draine les particules produites par les distributeurs.
pub fn take_dispenser_particles() -> Vec<DispenserParticle> {
    DISPENSER_PARTICLES.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide le registre de particules (tests, changement de monde).
pub fn clear_dispenser_particles() {
    DISPENSER_PARTICLES.with(|slot| slot.borrow_mut().clear());
}

/// Draine les événements de niveau (`levelEvent` 2000/2001) en attente.
pub fn take_dispenser_level_events() -> Vec<DispenserLevelEvent> {
    DISPENSER_LEVEL_EVENTS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide le registre d'événements de niveau (tests).
pub fn clear_dispenser_level_events() {
    DISPENSER_LEVEL_EVENTS.with(|slot| slot.borrow_mut().clear());
}

/// Draine les demandes d'équipement d'armure sur les mobs.
pub fn take_dispenser_mob_armor() -> Vec<DispenserArmorRequest> {
    DISPENSER_MOB_ARMOR.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide le registre des demandes d'armure sur mobs (tests).
pub fn clear_dispenser_mob_armor() {
    DISPENSER_MOB_ARMOR.with(|slot| slot.borrow_mut().clear());
}

fn queue_particle(world: &mut World, particle: DispenserParticle) {
    let _ = world;
    DISPENSER_PARTICLES.with(|slot| slot.borrow_mut().push(particle));
}

fn queue_level_event(world: &mut World, event: DispenserLevelEvent) {
    let _ = world;
    DISPENSER_LEVEL_EVENTS.with(|slot| slot.borrow_mut().push(event));
}

/// Émet `levelEvent(1505/2005, pos, count)` (`BoneMealItem.addGrowthParticles`)
/// pour un bloc autre que le distributeur (poudre d'os joueur, œuf de tortue
/// posé sur du sable). Les particules sont drainées par l'app via
/// [`take_dispenser_particles`] ; `count == 0` vaut 15 particules comme Vanilla.
pub fn emit_growth_particles(world: &mut World, pos: Pos, count: i32) {
    add_growth_particles(world, pos, count);
}

/// Émet `levelEvent(2001, pos, Block.getId(state))` (casse d'un bloc hors
/// distributeur : œuf de tortue décrémenté/éclos, échafaudage détruit par
/// instabilité). L'app en déduit particules de destruction et son `SoundType`
/// via [`take_dispenser_level_events`].
pub fn emit_block_break_level_event(world: &mut World, pos: Pos, state: u16) {
    queue_level_event(world, DispenserLevelEvent::BlockBreak { pos, state });
}

/// Émet `levelEvent(1504, tip, 0)` : goutte suspendue de stalactite
/// (`PointedDripstoneBlock.spawnDripParticle`) à la pointe `tip` (liquide
/// `lava` = vrai pour la lave, faux pour l'eau).
pub fn emit_dripstone_drip_event(world: &mut World, tip: Pos, lava: bool) {
    queue_level_event(world, DispenserLevelEvent::DripstoneDrip { pos: tip, lava });
}

/// Émet `levelEvent(1045, pos, 0)` : son local d'atterrissage d'une stalactite
/// brisée (`PointedDripstoneBlock.onBrokenAfterFall`).
pub fn emit_pointed_dripstone_land_event(world: &mut World, pos: Pos) {
    queue_level_event(world, DispenserLevelEvent::PointedDripstoneLand { pos });
}

/// Émet `levelEvent(1046/1047, pos, 0)` : son local de goutte de lave/eau dans
/// un chaudron (`CauldronBlock`/`LayeredCauldronBlock.receiveStalactiteDrip`).
pub fn emit_cauldron_drip_event(world: &mut World, pos: Pos, lava: bool) {
    queue_level_event(world, DispenserLevelEvent::CauldronDrip { pos, lava });
}

/// Émet `levelEvent(2009, pos, 0)` : éponge mouillée séchée en dimension
/// ultra-chaude (`WetSpongeBlock.onPlace`). L'app crée 8 particules `CLOUD`.
pub fn emit_wet_sponge_dry_event(world: &mut World, pos: Pos) {
    queue_level_event(world, DispenserLevelEvent::WetSpongeDry { pos });
}

// ────────────────────────── Comportements par item ───────────────────────────

/// Demande différée de tonte d'un mouton par un distributeur
/// (`ShearsDispenseItemBehavior.tryShearLivingEntity`) : le module ne voit pas
/// `App::mobs` ; l'app (`App::resolve_dispenser_shears`) cherche un mouton
/// tondable dans le bloc `front`, le tond et applique durabilité/sons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispenserShearRequest {
    /// Position du distributeur (état + slot des cisailles).
    pub dispenser: Pos,
    /// Bloc devant le distributeur (`AABB` de recherche du mouton).
    pub front: Pos,
    /// Slot tiré par `DispenserBlockEntity.getRandomSlot`.
    pub slot: usize,
}

/// Emplacement d'équipement visé par `Mob.getEquipmentSlotForItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispenserEquipSlot {
    Feet,
    Legs,
    Chest,
    Head,
    MainHand,
    OffHand,
}

/// Demande différée d'équipement d'armure/tête (`ArmorItem.dispenseArmor`) :
/// les entités (`App::worlds.armor_stands`) ne sont pas visibles du monde.
/// `optional = true` pour les têtes/citrouille/tête de wither
/// (`OptionalDispenseItemBehavior` : échec = item conservé + son `fail`) ;
/// `optional = false` pour `ArmorItem`/élytre/bouclier (échec = éjection par
/// défaut, item consommé).
#[derive(Debug, Clone, PartialEq)]
pub struct DispenserArmorRequest {
    pub dispenser: Pos,
    pub front: Pos,
    pub facing: Dir,
    pub slot: usize,
    /// Un exemplaire de la pile (sans consommer le slot tant que l'app n'a
    /// pas résolu la demande).
    pub item: ItemStack,
    /// Métadonnées typées du slot (enchantements, teinte, etc.).
    pub meta: Option<ItemMeta>,
    pub equip_slot: DispenserEquipSlot,
    pub optional: bool,
    /// `Equipable.getEquipSound()` joué par `LivingEntity.onEquipItem` quand
    /// `setItemSlot` réussit (`item.armor.equip_*`, ou `..._generic` pour
    /// crâne/citrouille/bouclier). L'app doit le jouer à la position de
    /// l'entité équipée (câblage différé documenté dans l'en-tête).
    pub equip_sound: &'static str,
}

/// Équipement de monture distribué (`OptionalDispenseItemBehavior` de selle,
/// armure de cheval, tapis de lama et coffre : succès = consommation, échec =
/// éjection par défaut ; le son est toujours `block.dispenser.dispense`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispenserMobEquip {
    Saddle,
    HorseArmor(HorseArmor),
    Carpet(SheepColor),
    Chest,
}

/// Demande différée d'équipement d'un mob (`App::mobs`).
#[derive(Debug, Clone, PartialEq)]
pub struct DispenserMobEquipRequest {
    pub dispenser: Pos,
    pub front: Pos,
    pub facing: Dir,
    pub slot: usize,
    /// Un exemplaire de la pile.
    pub item: ItemStack,
    pub action: DispenserMobEquip,
}

/// Comportement d'un item (`DispenseItemBehavior.bootStrap` porté).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behavior {
    /// Flèche (`AbstractProjectileDispenseBehavior`, `Items.ARROW`).
    Arrow,
    /// Œuf lancé (`ThrownEgg`).
    Egg,
    /// Boule de neige lancée (`Snowball`).
    Snowball,
    /// `DispensibleContainerItem.emptyContents` (seau plein).
    WaterBucket,
    LavaBucket,
    /// `Blocks.TNT` : amorce un `PrimedTnt` devant.
    Tnt,
    /// `BoneMealItem.growCrop` (cultures).
    BoneMeal,
    /// Seau vide : `BucketPickup.pickupBlock` (source d'eau/lave).
    Bucket,
    /// Briquet : feu, feux de camp/bougies, sinon TNT (`use` Vanilla).
    FlintAndSteel,
    /// Bouteille de verre : ruche pleine → miel, fluide eau → potion d'eau.
    GlassBottle,
    /// Pierre lumineuse : charge une ancre de réapparition devant.
    Glowstone,
    /// Cisailles : ruche pleine → 3 rayons de miel + durabilité.
    Shears,
    /// Rayon de miel : cire un bloc de cuivre devant (`HoneycombItem`).
    Honeycomb,
    /// Seau de neige poudreuse : pose le bloc dans un air strict.
    PowderSnowBucket,
    /// Seau de mob (`MobBucketItem` : poissons, axolotl, têtard) : vide l'eau
    /// puis fait apparaître le mob devant, rend un seau vide.
    MobBucket(MobKind, &'static str),
    /// Potion jetable (`ThrownPotion`, `lingering = false`).
    SplashPotion,
    /// Potion persistante (`ThrownPotion`, `lingering = true`).
    LingeringPotion,
    /// Bouteille d'expérience (`ThrownExperienceBottle`).
    ExperienceBottle,
    /// Potion d'eau (`Items.POTION` + `Potions.WATER`) : convertit la terre en
    /// boue (`CONVERTABLE_TO_MUD`), sinon éjectée.
    WaterPotion,
    /// Œuf de spawn (`DefaultDispenseItemBehavior` des `SpawnEggItem`).
    SpawnEgg,
    /// Fusée de feu d'artifice (`FireworkRocketEntity`, `shotAtAngle = true`).
    Firework,
    /// Charge de feu : `SmallFireball` (et non allumage, comportement joueur).
    FireCharge,
    /// Bateau (`BoatDispenseItemBehavior`, essence + coffre).
    Boat(BoatKind, bool),
    /// Armor stand posé devant (`EntityType.ARMOR_STAND.spawn`).
    ArmorStand,
    /// Wagonnet sur rail / air au-dessus d'un rail (`MinecartItem`).
    Minecart(MinecartKind),
    /// Pièce d'armure, élytre ou bouclier (`ArmorItem.DISPENSE_ITEM_BEHAVIOR`).
    ArmorItem,
    /// Têtes/skulls (`OptionalDispenseItemBehavior` → `dispenseArmor`).
    Head,
    /// Tête de wither squelettique : pose sur motif de base, sinon armure.
    WitherSkull,
    /// Citrouille sculptée : motif golem, sinon armure.
    CarvedPumpkin,
    /// Selle (`Saddleable`, `OptionalDispenseItemBehavior`).
    Saddle,
    /// Armure de cheval (`AbstractHorse.canWearArmor`).
    HorseArmor(HorseArmor),
    /// Tapis de lama (`Llama.isArmor`).
    Carpet(SheepColor),
    /// Coffre de monture (`AbstractChestedHorse`).
    Chest,
    /// Boîte de shulker (`ShulkerBoxDispenseBehavior`) : pose le bloc devant.
    ShulkerBox,
    /// `DefaultDispenseItemBehavior` (item éjecté).
    Default,
}

/// `Direction.toYRot()` (données 2D : sud=0, ouest=1, nord=2, est=3 ;
/// verticales `-1` → `(-1 & 3) * 90 = 270`).
fn direction_to_y_rot(dir: Dir) -> f32 {
    let data2d: i32 = match dir {
        Dir::South => 0,
        Dir::West => 1,
        Dir::North => 2,
        Dir::East => 3,
        Dir::Down | Dir::Up => -1,
    };
    ((data2d & 3) * 90) as f32
}

/// Lacet Java (`0 = +Z`) → lacet moteur (`0 = +X`, `engine = java + 90`).
fn java_yaw_to_engine(yaw: f32) -> f32 {
    (yaw + 90.0).rem_euclid(360.0)
}

/// `RotationSegment.convertToSegment(Direction)` : `get2DDataValue() << 2`
/// (vertical → 0) : sud=0, ouest=4, nord=8, est=12.
fn skull_rotation(dir: Dir) -> u32 {
    let data2d: i32 = match dir {
        Dir::South => 0,
        Dir::West => 1,
        Dir::North => 2,
        Dir::East => 3,
        Dir::Down | Dir::Up => return 0,
    };
    (data2d << 2) as u32
}

/// Essence + coffre d'un item de bateau (`BoatDispenseItemBehavior` enregistré
/// pour les 9 essences et leurs variantes coffre, `bamboo_chest_raft` inclus).
fn boat_item_info(name: &str) -> Option<(BoatKind, bool)> {
    let (essence, chest) = if let Some(base) = name.strip_suffix("_chest_boat") {
        (base, true)
    } else if let Some(base) = name.strip_suffix("_chest_raft") {
        (base, true)
    } else if let Some(base) = name.strip_suffix("_boat") {
        (base, false)
    } else if let Some(base) = name.strip_suffix("_raft") {
        (base, false)
    } else {
        return None;
    };
    let kind = match essence {
        "oak" => BoatKind::Oak,
        "spruce" => BoatKind::Spruce,
        "birch" => BoatKind::Birch,
        "jungle" => BoatKind::Jungle,
        "acacia" => BoatKind::Acacia,
        "dark_oak" => BoatKind::DarkOak,
        "mangrove" => BoatKind::Mangrove,
        "cherry" => BoatKind::Cherry,
        "bamboo" => BoatKind::Bamboo,
        _ => return None,
    };
    Some((kind, chest))
}

/// Type de wagonnet d'un item (`MinecartItem`).
fn minecart_kind_of_item(name: &str) -> Option<MinecartKind> {
    match name {
        "minecart" => Some(MinecartKind::Rideable),
        "chest_minecart" => Some(MinecartKind::Chest),
        "furnace_minecart" => Some(MinecartKind::Furnace),
        "hopper_minecart" => Some(MinecartKind::Hopper),
        "tnt_minecart" => Some(MinecartKind::Tnt),
        "spawner_minecart" => Some(MinecartKind::Spawner),
        "command_block_minecart" => Some(MinecartKind::CommandBlock),
        _ => None,
    }
}

/// Couleur d'un tapis (`ItemTags.WOOL_CARPETS` : les 16 `DyeColor`).
fn carpet_color_of_item(name: &str) -> Option<SheepColor> {
    Some(match name {
        "white_carpet" => SheepColor::White,
        "orange_carpet" => SheepColor::Orange,
        "magenta_carpet" => SheepColor::Magenta,
        "light_blue_carpet" => SheepColor::LightBlue,
        "yellow_carpet" => SheepColor::Yellow,
        "lime_carpet" => SheepColor::Lime,
        "pink_carpet" => SheepColor::Pink,
        "gray_carpet" => SheepColor::Gray,
        "light_gray_carpet" => SheepColor::LightGray,
        "cyan_carpet" => SheepColor::Cyan,
        "purple_carpet" => SheepColor::Purple,
        "blue_carpet" => SheepColor::Blue,
        "brown_carpet" => SheepColor::Brown,
        "green_carpet" => SheepColor::Green,
        "red_carpet" => SheepColor::Red,
        "black_carpet" => SheepColor::Black,
        _ => return None,
    })
}

/// `HorseArmorItem` d'un item (`Horse.isArmor`).
fn horse_armor_of_item(name: &str) -> Option<HorseArmor> {
    Some(match name {
        "leather_horse_armor" => HorseArmor::Leather,
        "iron_horse_armor" => HorseArmor::Iron,
        "golden_horse_armor" | "gold_horse_armor" => HorseArmor::Gold,
        "diamond_horse_armor" => HorseArmor::Diamond,
        _ => return None,
    })
}

/// `Mob.getEquipmentSlotForItem` : `Equipable` (armures, élytre, bouclier,
/// citrouille sculptée, têtes/skulls) sinon `MAINHAND`.
fn equip_slot_for_name(name: &str) -> DispenserEquipSlot {
    if name.ends_with("_boots") {
        DispenserEquipSlot::Feet
    } else if name.ends_with("_leggings") {
        DispenserEquipSlot::Legs
    } else if name.ends_with("_chestplate") || name == "elytra" {
        DispenserEquipSlot::Chest
    } else if name.ends_with("_helmet")
        || name == "carved_pumpkin"
        || name.ends_with("_head")
        || name.ends_with("_skull")
    {
        DispenserEquipSlot::Head
    } else if name == "shield" {
        DispenserEquipSlot::OffHand
    } else {
        DispenserEquipSlot::MainHand
    }
}

/// `ArmorItem.DISPENSE_ITEM_BEHAVIOR` : toutes les `ArmorItem` + `ElytraItem`
/// + `ShieldItem` (enregistrés dans leurs constructeurs respectifs).
fn is_armor_dispense_item(name: &str) -> bool {
    name.ends_with("_helmet")
        || name.ends_with("_chestplate")
        || name.ends_with("_leggings")
        || name.ends_with("_boots")
        || matches!(name, "elytra" | "shield")
}

/// Têtes enregistrées avec `OptionalDispenseItemBehavior` → `dispenseArmor`.
fn is_optional_head_item(name: &str) -> bool {
    matches!(
        name,
        "creeper_head"
            | "zombie_head"
            | "dragon_head"
            | "skeleton_skull"
            | "piglin_head"
            | "player_head"
    )
}

/// Nom technique d'une pile (item pur ou bloc).
fn stack_name(stack: ItemStack) -> &'static str {
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// `MobBucketItem` : `(type d'entité, son de vidage)` des 6 seaux de mobs
/// enregistrés dans `DispenseItemBehavior.bootStrap` (`Items.java:896-901`).
fn mob_bucket_info(name: &str) -> Option<(MobKind, &'static str)> {
    Some(match name {
        "pufferfish_bucket" => (MobKind::Pufferfish, "item.bucket.empty_fish"),
        "salmon_bucket" => (MobKind::Salmon, "item.bucket.empty_fish"),
        "cod_bucket" => (MobKind::Cod, "item.bucket.empty_fish"),
        "tropical_fish_bucket" => (MobKind::TropicalFish, "item.bucket.empty_fish"),
        "axolotl_bucket" => (MobKind::Axolotl, "item.bucket.empty_axolotl"),
        "tadpole_bucket" => (MobKind::Tadpole, "item.bucket.empty_tadpole"),
        _ => return None,
    })
}

/// `Equipable.get(stack).getEquipSound()` (`ArmorItem.getEquipSound`,
/// `ElytraItem`, `ShieldItem`, `AbstractSkullBlock`,
/// `EquipableCarvedPumpkinBlock`). Appelé par `LivingEntity.onEquipItem` à
/// chaque `setItemSlot` réussi (le premier tick d'existence est ignoré côté
/// Vanilla ; non modélisé ici).
fn equip_sound_for_name(name: &str) -> &'static str {
    crate::inventory::equip_sound_for_name(name)
}

/// `DispenserBlock.getDispenseMethod` : comportement par item.
fn behavior_of(stack: ItemStack) -> Behavior {
    let name = stack_name(stack);
    if let Some((kind, chest)) = boat_item_info(name) {
        return Behavior::Boat(kind, chest);
    }
    if let Some(kind) = minecart_kind_of_item(name) {
        return Behavior::Minecart(kind);
    }
    if let Some((kind, sound)) = mob_bucket_info(name) {
        return Behavior::MobBucket(kind, sound);
    }
    if let Some(color) = carpet_color_of_item(name) {
        return Behavior::Carpet(color);
    }
    if let Some(armor) = horse_armor_of_item(name) {
        return Behavior::HorseArmor(armor);
    }
    match name {
        "arrow" | "tipped_arrow" | "spectral_arrow" => Behavior::Arrow,
        "egg" => Behavior::Egg,
        "snowball" => Behavior::Snowball,
        "water_bucket" => Behavior::WaterBucket,
        "lava_bucket" => Behavior::LavaBucket,
        "tnt" => Behavior::Tnt,
        "bone_meal" => Behavior::BoneMeal,
        "bucket" => Behavior::Bucket,
        "flint_and_steel" => Behavior::FlintAndSteel,
        "glass_bottle" => Behavior::GlassBottle,
        "glowstone" => Behavior::Glowstone,
        "shears" => Behavior::Shears,
        "honeycomb" => Behavior::Honeycomb,
        "powder_snow_bucket" => Behavior::PowderSnowBucket,
        "splash_potion" => Behavior::SplashPotion,
        "lingering_potion" => Behavior::LingeringPotion,
        "experience_bottle" => Behavior::ExperienceBottle,
        "potion" => Behavior::WaterPotion,
        "firework_rocket" => Behavior::Firework,
        "fire_charge" => Behavior::FireCharge,
        "armor_stand" => Behavior::ArmorStand,
        "wither_skeleton_skull" => Behavior::WitherSkull,
        "carved_pumpkin" => Behavior::CarvedPumpkin,
        "saddle" => Behavior::Saddle,
        "chest" => Behavior::Chest,
        name if is_optional_head_item(name) => Behavior::Head,
        name if is_armor_dispense_item(name) => Behavior::ArmorItem,
        name if crate::app::spawn_egg_kind(name).is_some() => Behavior::SpawnEgg,
        _ if crate::world::block_entity::shulker_box::shulker_box_block_of_stack(stack).is_some() => {
            Behavior::ShulkerBox
        }
        _ => Behavior::Default,
    }
}

/// Son à jouer par l'app pour un distributeur/goutteur (`levelEvent`
/// 1000/1001/1002, et sons spécifiques des comportements).
fn queue_sound(
    world: &mut World,
    pos: Pos,
    name: &'static str,
    volume: f32,
    pitch: f32,
) {
    world
        .pending_dispenser_sounds
        .push((pos, name, volume, pitch));
}

// ─────────────────────── Motifs (BlockPattern) ──────────────────────────────

/// Motifs fixes des blocs `CarvedPumpkinBlock` et `WitherSkullBlock` (1.20.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockPatternKind {
    SnowBase,
    SnowFull,
    IronBase,
    IronFull,
    WitherBase,
    WitherFull,
}

impl BlockPatternKind {
    fn dims(self) -> (i32, i32) {
        match self {
            BlockPatternKind::SnowBase | BlockPatternKind::SnowFull => (1, 3),
            BlockPatternKind::IronBase
            | BlockPatternKind::IronFull
            | BlockPatternKind::WitherBase
            | BlockPatternKind::WitherFull => (3, 3),
        }
    }
}

/// Occurrence d'un motif (`BlockPattern.BlockPatternMatch`).
#[derive(Debug, Clone, Copy)]
struct BlockPatternMatch {
    kind: BlockPatternKind,
    origin: Pos,
    forwards: Dir,
    up: Dir,
}

/// `BlockPattern.translateAndRotate(origin, forwards, up, i, j, k)` :
/// `origin + up×(-j) + (forwards × up)×i + forwards×k`.
fn pattern_cell_position(
    m: &BlockPatternMatch,
    i: i32,
    j: i32,
    k: i32,
) -> Pos {
    let (fx, fy, fz) = m.forwards.offset();
    let (ux, uy, uz) = m.up.offset();
    let (cx, cy, cz) = (fy * uz - fz * uy, fz * ux - fx * uz, fx * uy - fy * ux);
    (
        m.origin.0 + ux * (-j) + cx * i + fx * k,
        m.origin.1 + uy * (-j) + cy * i + fy * k,
        m.origin.2 + uz * (-j) + cz * i + fz * k,
    )
}

fn pattern_cell_matches(kind: BlockPatternKind, i: i32, j: i32, state: u16) -> bool {
    use BlockPatternKind::*;
    let name = crate::minecraft_data::block_name(block_of_state(state));
    let air = crate::world::block::is_air_state(state);
    let any = |_| true;
    let snow = |_| name == "snow_block";
    let iron = |_| name == "iron_block";
    let pumpkin = |_| matches!(name, "carved_pumpkin" | "jack_o_lantern");
    let base = |_| matches!(name, "soul_sand" | "soul_soil");
    let skull = |_| matches!(name, "wither_skeleton_skull" | "wither_skeleton_wall_skull");
    let is_air = |_| air;
    match kind {
        SnowBase => {
            if j == 0 {
                true
            } else {
                snow(i)
            }
        }
        SnowFull => match j {
            0 => pumpkin(i),
            _ => snow(i),
        },
        IronBase => match (i, j) {
            (_, 0) => {
                if i == 1 {
                    any(i)
                } else {
                    is_air(i)
                }
            }
            (_, 1) => iron(i),
            (_, 2) => {
                if i == 1 {
                    iron(i)
                } else {
                    is_air(i)
                }
            }
            _ => false,
        },
        IronFull => match (i, j) {
            (_, 0) => match i {
                1 => pumpkin(i),
                _ => is_air(i),
            },
            (_, 1) => iron(i),
            (_, 2) => match i {
                1 => iron(i),
                _ => is_air(i),
            },
            _ => false,
        },
        WitherBase => match j {
            0 => true,
            1 => base(i),
            2 => {
                if i == 1 {
                    base(i)
                } else {
                    is_air(i)
                }
            }
            _ => false,
        },
        WitherFull => match j {
            0 => skull(i),
            1 => base(i),
            2 => {
                if i == 1 {
                    base(i)
                } else {
                    is_air(i)
                }
            }
            _ => false,
        },
    }
}

fn pattern_matches_at(
    world: &World,
    kind: BlockPatternKind,
    origin: Pos,
    forwards: Dir,
    up: Dir,
) -> bool {
    let (w, h) = kind.dims();
    let m = BlockPatternMatch {
        kind,
        origin,
        forwards,
        up,
    };
    for j in 0..h {
        for i in 0..w {
            let p = pattern_cell_position(&m, i, j, 0);
            let state = world.get_state_world(p.0, p.1, p.2);
            if !pattern_cell_matches(kind, i, j, state) {
                return false;
            }
        }
    }
    true
}

/// `BlockPattern.find(level, pos)` : balaye les origines dans le cube
/// `pos..pos+(max(w,h)-1)` puis toutes les paires orthogonales
/// (`forwards`, `up`) dans l'ordre de `Direction.values()`.
fn find_pattern(world: &World, kind: BlockPatternKind, pos: Pos) -> Option<BlockPatternMatch> {
    let (w, h) = kind.dims();
    let n = w.max(h).max(1);
    for dx in 0..n {
        for dy in 0..n {
            for dz in 0..n {
                let origin = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                for forwards in Dir::ALL {
                    for up in Dir::ALL {
                        if up == forwards || up == forwards.opposite() {
                            continue;
                        }
                        if pattern_matches_at(world, kind, origin, forwards, up) {
                            return Some(BlockPatternMatch {
                                kind,
                                origin,
                                forwards,
                                up,
                            });
                        }
                    }
                }
            }
        }
    }
    None
}

/// `CarvedPumpkinBlock/WitherSkullBlock.clearPatternBlocks` : remet toutes les
/// cellules du motif à l'air (sans toucher aux blocs d'air déjà vides).
fn clear_pattern(
    world: &mut World,
    m: &BlockPatternMatch,
    dirty: &mut Vec<ChunkKey>,
) {
    let (w, h) = m.kind.dims();
    for j in 0..h {
        for i in 0..w {
            let p = pattern_cell_position(m, i, j, 0);
            let state = world.get_state_world(p.0, p.1, p.2);
            if !crate::world::block::is_air_state(state) {
                // `CarvedPumpkinBlock.clearPatternBlocks` /
                // `WitherSkullBlock.clearPatternBlocks` :
                // `levelEvent(2001, pos, Block.getId(state))` avant la mise à
                // l'air (particules/son de destruction de l'ancien bloc).
                queue_level_event(
                    world,
                    DispenserLevelEvent::BlockBreak { pos: p, state },
                );
                world.set_state_world(p.0, p.1, p.2, crate::world::chunk::BLOCK_AIR);
                // Les têtes du motif emportent leur `SkullBlockEntity`.
                super::forget(p);
                dirty.push(chunk_key_of(p));
            }
        }
    }
}

/// `WitherSkullBlock.canSpawnMob` : difficulté ≠ paisible, Y ≥ min+2
/// (coordonnées moteur locales : min = 0) et motif de base présent.
fn wither_skull_can_spawn_mob(world: &World, pos: Pos) -> bool {
    pos.1 >= 2
        && world.difficulty != 0
        && find_pattern(world, BlockPatternKind::WitherBase, pos).is_some()
}

/// `WitherSkullBlock.checkSpawn` : motif complet (3 têtes + croix de base) →
/// wither au centre de la base (`(1, 2, 0)`), nettoyage du motif et yaw
/// `forwards.axis == X ? 0 : 90` (Java). Retourne le mob à mettre en file.
pub(crate) fn wither_skull_check_spawn(
    world: &mut World,
    pos: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> Option<crate::entity::mob::Mob> {
    if world.difficulty == 0 || pos.1 < 0 {
        return None;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let name = crate::minecraft_data::block_name(block_of_state(state));
    if !matches!(
        name,
        "wither_skeleton_skull" | "wither_skeleton_wall_skull"
    ) {
        return None;
    }
    let m = find_pattern(world, BlockPatternKind::WitherFull, pos)?;
    let cell = pattern_cell_position(&m, 1, 2, 0);
    clear_pattern(world, &m, dirty);
    let position = Vector3::new(
        cell.0 as f32 + 0.5,
        cell.1 as f32 + 0.55,
        cell.2 as f32 + 0.5,
    );
    let mut mob = crate::entity::mob::Mob::new(
        crate::entity::registry::MobKind::Wither,
        position,
        rng,
    );
    let java_yaw = if matches!(m.forwards, Dir::East | Dir::West) {
        0.0
    } else {
        90.0
    };
    let yaw = java_yaw_to_engine(java_yaw);
    mob.yaw = yaw;
    mob.prev_yaw = yaw;
    mob.head_yaw = yaw;
    mob.prev_head_yaw = yaw;
    Some(mob)
}

/// `CarvedPumpkinBlock.canSpawnGolem` : base golem de neige ou de fer.
fn carved_pumpkin_can_spawn_golem(world: &World, pos: Pos) -> bool {
    find_pattern(world, BlockPatternKind::SnowBase, pos).is_some()
        || find_pattern(world, BlockPatternKind::IronBase, pos).is_some()
}

/// `CarvedPumpkinBlock.trySpawnGolem` (appelé par `onPlace` après la pose de
/// la citrouille) : neige d'abord, puis fer ; `spawnGolemInWorld` place le
/// golem au bloc `(0,2,0)` (neige) ou `(1,2,0)` (fer) : `centre + 0.05` en Y,
/// yaw Java 0, `IronGolem.setPlayerCreated(true)` pour le fer.
fn carved_pumpkin_try_spawn_golem(
    world: &mut World,
    pos: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> Option<crate::entity::mob::Mob> {
    use crate::entity::registry::MobKind;
    let (kind, m, cell) =
        if let Some(m) = find_pattern(world, BlockPatternKind::SnowFull, pos) {
            let cell = pattern_cell_position(&m, 0, 2, 0);
            (MobKind::SnowGolem, m, cell)
        } else if let Some(m) = find_pattern(world, BlockPatternKind::IronFull, pos) {
            let cell = pattern_cell_position(&m, 1, 2, 0);
            (MobKind::IronGolem, m, cell)
        } else {
            return None;
        };
    clear_pattern(world, &m, dirty);
    let position = Vector3::new(
        cell.0 as f32 + 0.5,
        cell.1 as f32 + 0.05,
        cell.2 as f32 + 0.5,
    );
    let mut mob = crate::entity::mob::Mob::new(kind, position, rng);
    let yaw = java_yaw_to_engine(0.0);
    mob.yaw = yaw;
    mob.prev_yaw = yaw;
    mob.head_yaw = yaw;
    mob.prev_head_yaw = yaw;
    if kind == MobKind::IronGolem {
        if let Some(state) = &mut mob.iron_golem {
            state.player_created = true;
        }
    }
    Some(mob)
}

// ───────────────────────────── Déclenchement ─────────────────────────────────

/// `DispenserBlock.tick` → `dispenseFrom` : tire un slot au hasard et exécute
/// le comportement de l'item. `dirty` reçoit les chunks dont un bloc a changé
/// (seaux, briquet, insertion… — à re-mailler par l'appelant).
///
/// `false` si le bloc à `pos` n'est plus un distributeur/goutteur (tick
/// orphelin). Les sons `levelEvent 1000/1001/1002/…` passent par
/// `World::pending_dispenser_sounds`, l'animation `levelEvent 2000` par
/// [`take_dispenser_level_events`].
pub fn dispense_from(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    let dropper = if is_dropper_block(block) {
        true
    } else if is_dispenser_block(block) {
        false
    } else {
        return false;
    };
    let Some(facing) = crate::world::block::property(state, "facing").and_then(Dir::from_name)
    else {
        return false;
    };

    // Le block entity fait un aller-retour par le registre : le tick ne tient
    // jamais le verrou (un hopper voisin peut pousser pendant le tirage).
    let mut be = match super::take(pos) {
        Some(BlockEntity::Dispenser(d)) => d,
        Some(other) => {
            super::store(pos, other);
            DispenserState::new(dropper)
        }
        None => {
            let mut d = DispenserState::new(dropper);
            // Conteneur randomisable de structure : table en attente (même
            // carte que les coffres/tonneaux), tirée ici (`getRandomSlot` →
            // `unpackLootTable`).
            if let Some(entry) = super::take_pending_chest_loot_entry(pos) {
                d.loot_table = Some(entry.table);
                d.loot_table_seed = entry.seed;
            }
            d
        }
    };
    // Le **bloc** fait foi (un état orphelin de l'autre type est corrigé).
    be.dropper = dropper;

    let mut rng = world.random_tick_rng;
    be.unpack_loot(&mut rng);
    let Some(slot) = be.random_slot(&mut rng) else {
        world.random_tick_rng = rng;
        // `levelEvent(1001)` : `block.dispenser.fail`.
        queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
        // `DispenserBlock.dispenseFrom` émet `BLOCK_ACTIVATE` sur un
        // distributeur vide ; `DropperBlock.dispenseFrom` non.
        if !dropper {
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::BlockActivate,
                [
                    pos.0 as f64 + 0.5,
                    pos.1 as f64 + 0.5,
                    pos.2 as f64 + 0.5,
                ],
                crate::world::game_event::GameEventContext::new(false, None),
            );
        }
        super::store(pos, BlockEntity::Dispenser(be));
        return true;
    };

    let stack = be.slots[slot];
    let slot_meta = super::item_meta_at(pos, slot);
    let was_glass_bottle = behavior_of(stack) == Behavior::GlassBottle;
    let new_stack = if dropper {
        dropper_dispense(world, pos, facing, stack, slot_meta.as_ref(), &mut rng)
    } else {
        dispenser_dispense(
            world,
            pos,
            facing,
            stack,
            slot,
            &mut rng,
            dirty,
            &mut be,
            slot_meta.as_ref(),
        )
    };
    be.slots[slot] = new_stack;
    if new_stack.is_empty() {
        // La pile consommée (dernier exemplaire) ne doit pas laisser sa
        // métadonnée latérale sur le slot.
        super::clear_item_meta_slot(pos, slot);
    }
    if was_glass_bottle {
        // `PotionUtils.setPotion(..., Potions.WATER)` : la potion d'eau créée
        // dans le distributeur porte la méta `potion = water`.
        ensure_water_potion_meta(pos, &be);
    }
    world.random_tick_rng = rng;
    super::store(pos, BlockEntity::Dispenser(be));
    true
}

/// `DispenserBlock.dispenseFrom` (distributeur).
fn dispenser_dispense(
    world: &mut World,
    pos: Pos,
    facing: Dir,
    stack: ItemStack,
    slot: usize,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
    container: &mut DispenserState,
    slot_meta: Option<&crate::minecraft_data::ItemMeta>,
) -> ItemStack {
    let front = offset(pos, facing);
    // Tout comportement enregistré étend `DefaultDispenseItemBehavior`, dont
    // `dispense()` appelle toujours `playAnimation` :
    // `levelEvent(2000, pos, facing.get3DDataValue())`.
    queue_level_event(
        world,
        DispenserLevelEvent::DispenserAnimation { pos, facing },
    );
    match behavior_of(stack) {
        Behavior::Arrow => {
            let disp = dispense_position(pos, facing);
            let mut p = projectile::Projectile::arrow_from_player(
                cgmath::Point3::new(disp.x, disp.y, disp.z),
                shoot_dir(facing),
                // `AbstractProjectileDispenseBehavior.getPower() = 1.1` (le
                // constructeur multiplie par 3) ; pickup ALLOWED (joueur non
                // créatif). L'incertitude Vanilla (6.0) n'est pas exposée par
                // le constructeur (1.0, documenté).
                1.1 / 3.0,
                false,
                Vector3::new(0.0, 0.0, 0.0),
                true,
                rng,
            );
            // `ArrowItem.createArrow` (`Arrow.setEffectsFromItem`) /
            // `SpectralArrowItem.createArrow` : `Items.TIPPED_ARROW` applique
            // Potion/CustomPotionEffects au projectile, `Items.SPECTRAL_ARROW`
            // produit un `SpectralArrow` (Glowing 200 ticks à l'impact).
            p.apply_arrow_item(stack_name(stack), slot_meta);
            // Le constructeur abaisse la position de 0.1 (`AbstractArrow`) ;
            // Vanilla pose le projectile à la position de distribution.
            p.position = disp;
            p.prev_position = disp;
            projectile::spawn_projectile(p);
            queue_sound(world, pos, "block.dispenser.launch", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::Egg | Behavior::Snowball => {
            let kind = if behavior_of(stack) == Behavior::Egg {
                ProjectileKind::Egg
            } else {
                ProjectileKind::Snowball
            };
            let disp = dispense_position(pos, facing);
            let mut p = projectile::Projectile::thrown(
                kind,
                cgmath::Point3::new(disp.x, disp.y, disp.z),
                shoot_dir(facing),
                Vector3::new(0.0, 0.0, 0.0),
                true,
                rng,
            );
            // Vanilla : vitesse 1.1, incertitude 6.0 ; `thrown` (lancer joueur)
            // utilise 1.5/1.0 — écart documenté.
            p.position = disp;
            projectile::spawn_projectile(p);
            queue_sound(world, pos, "block.dispenser.launch", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::WaterBucket | Behavior::LavaBucket => {
            let kind = if behavior_of(stack) == Behavior::WaterBucket {
                FluidKind::Water
            } else {
                FluidKind::Lava
            };
            match empty_fluid_bucket(world, front, kind, rng, dirty) {
                FluidEmpty::Placed => {
                    // `BucketItem.playEmptySound` : `gameEvent(FLUID_PLACE)` et
                    // `item.bucket.empty` / `item.bucket.empty_lava` à la case
                    // cible.
                    crate::world::game_event::emit(
                        world,
                        crate::world::game_event::GameEvent::FluidPlace,
                        [
                            front.0 as f64 + 0.5,
                            front.1 as f64 + 0.5,
                            front.2 as f64 + 0.5,
                        ],
                        crate::world::game_event::GameEventContext::new(false, None),
                    );
                    let sound = if kind == FluidKind::Water {
                        "item.bucket.empty"
                    } else {
                        "item.bucket.empty_lava"
                    };
                    queue_sound(world, front, sound, 1.0, 1.0);
                    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                    bucket_stack()
                }
                FluidEmpty::Evaporated => {
                    // Eau dans le Nether : `block.fire.extinguish` + fumée
                    // émis par le helper ; l'item devient un seau vide.
                    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                    bucket_stack()
                }
                FluidEmpty::Failed => default_dispense(world, pos, facing, stack, rng),
            }
        }
        Behavior::PowderSnowBucket => {
            // `SolidBucketItem.emptyContents` : uniquement dans un bloc d'air
            // strict (`isEmptyBlock`), pose la poudreuse, émet
            // `gameEvent(FLUID_PLACE)` et joue `placeSound` =
            // `SoundEvents.BUCKET_EMPTY_POWDER_SNOW` (`item.bucket.empty_powder_snow`,
            // pas `block.powder_snow.place` : vérifié dans `Items.java:892` et
            // `SolidBucketItem.java:getPlaceSound`).
            let target = world.get_state_world(front.0, front.1, front.2);
            if crate::world::block::is_air_state(target) {
                let snow = crate::world::block::default_state(
                    crate::world::gen::blocks::BLOCK_POWDER_SNOW,
                );
                world.set_state_world(front.0, front.1, front.2, snow);
                dirty.push(chunk_key_of(front));
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::FluidPlace,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, front, "item.bucket.empty_powder_snow", 1.0, 1.0);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                bucket_stack()
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::Tnt => {
            super::tnt::prime_unchecked(world, front, super::tnt::TntTrigger::Dispenser);
            // `DispenseItemBehavior` de `Blocks.TNT` :
            // `level.gameEvent(null, GameEvent.ENTITY_PLACE, blockpos)`.
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::EntityPlace,
                [
                    front.0 as f64 + 0.5,
                    front.1 as f64 + 0.5,
                    front.2 as f64 + 0.5,
                ],
                crate::world::game_event::GameEventContext::new(false, None),
            );
            // `entity.tnt.primed` est publié par `TntBlock.explode`
            // (`tnt::TntFx::Primed`, position du TNT amorcé, drainé par l'app).
            queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::BoneMeal => {
            // `OptionalDispenseItemBehavior` :
            // `growCrop(item, level, front) || growWaterPlant(item, level,
            // front, null)` ; succès → levelEvent 1505 (particules
            // HappyVillager + `item.bone_meal.use`) et consommation ;
            // échec → `setSuccess(false)`, pile conservée dans le slot, aucun
            // item éjecté, son `block.dispenser.fail` (1001).
            if bonemeal_action(world, front, rng, dirty) {
                add_growth_particles(world, front, 0);
                queue_sound(world, front, "item.bone_meal.use", 1.0, 1.0);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                consume_one(stack)
            } else {
                queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                stack
            }
        }
        Behavior::Bucket => {
            // `BucketPickup.pickupBlock` : eau/lave source, bloc waterloggé,
            // colonne à bulles, poudreuse (levelEvent 2001). Succès =
            // `gameEvent(FLUID_PICKUP)` puis le seau plein remplace la pile
            // vidée, sinon il est ajouté au conteneur (ou éjecté en repli).
            if let Some(item_name) = bucket_pickup(world, front, dirty) {
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::FluidPickup,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                let pickup = named_item_stack(item_name);
                let remaining = consume_one(stack);
                if remaining.is_empty() {
                    pickup
                } else {
                    if container.add_item(pickup).is_none() {
                        overflow_dispense(world, pos, facing, pickup, rng);
                    }
                    remaining
                }
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::MobBucket(kind, empty_sound) => {
            // `MobBucketItem` : `BucketItem.emptyContents` (contenu eau) puis
            // `checkExtraContent` → `EntityType.spawn(stack, ...,
            // MobSpawnType.BUCKET, true, false)` au bloc devant (x+0.5, y,
            // z+0.5, lacet aléatoire) + `gameEvent(ENTITY_PLACE)` au bloc
            // cible. `MobBucketItem.playEmptySound` joue seulement le son
            // dédié (pas de `FLUID_PLACE`).
            match empty_fluid_bucket(world, front, FluidKind::Water, rng, dirty) {
                FluidEmpty::Failed => default_dispense(world, pos, facing, stack, rng),
                outcome => {
                    if matches!(outcome, FluidEmpty::Placed) {
                        queue_sound(world, front, empty_sound, 1.0, 1.0);
                    }
                    let position = Vector3::new(
                        front.0 as f32 + 0.5,
                        front.1 as f32,
                        front.2 as f32 + 0.5,
                    );
                    let mut mob = crate::entity::mob::Mob::new(kind, position, rng);
                    // `MobBucketItem.spawn` : `loadFromBucketTag` puis
                    // `setFromBucket(true)` et `appendCustomNameConfig` sur le
                    // nom personnalisé du seau (`display.Name`).
                    mob.from_bucket = true;
                    if let Some(meta) = slot_meta {
                        if let Some(tag) = &meta.bucket_tag {
                            mob.apply_bucket_tag(tag);
                        }
                        if let Some(name) = &meta.custom_name {
                            mob.custom_name = Some(name.clone());
                        }
                    }
                    world.pending_dispenser_spawn_eggs.push(mob);
                    crate::world::game_event::emit(
                        world,
                        crate::world::game_event::GameEvent::EntityPlace,
                        [
                            front.0 as f64 + 0.5,
                            front.1 as f64 + 0.5,
                            front.2 as f64 + 0.5,
                        ],
                        crate::world::game_event::GameEventContext::new(false, None),
                    );
                    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                    bucket_stack()
                }
            }
        }
        Behavior::FlintAndSteel => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_block = block_of_state(target_state);
            let target_name = crate::minecraft_data::block_name(target_block);
            if crate::world::block::place_fire_at(world, front) {
                dirty.push(chunk_key_of(front));
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockPlace,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                damage_one(stack)
            } else if let Some(lit_state) = lightable_state(target_state, target_name) {
                // Feux de camp : le block entity miroir `lit` suit ; bougies :
                // simple propriété de bloc.
                if matches!(target_name, "campfire" | "soul_campfire") {
                    let mut campfire = match super::take(front) {
                        Some(BlockEntity::Campfire(c)) => c,
                        Some(other) => {
                            super::store(front, other);
                            super::CampfireState::new(false)
                        }
                        None => super::CampfireState::new(false),
                    };
                    campfire.light();
                    super::store(front, BlockEntity::Campfire(campfire));
                }
                world.set_state_world(front.0, front.1, front.2, lit_state);
                dirty.push(chunk_key_of(front));
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockChange,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                damage_one(stack)
            } else if super::tnt::is_tnt_block(target_block) {
                super::tnt::prime_at(world, front, super::tnt::TntTrigger::FlintAndSteel);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                damage_one(stack)
            } else {
                // `OptionalDispenseItemBehavior` en échec : l'outil reste dans
                // le distributeur (pas d'éjection), son fail.
                queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                stack
            }
        }
        Behavior::GlassBottle => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_block = block_of_state(target_state);
            let honey_full = crate::world::block_entity::beehive::is_beehive_block(target_block)
                && crate::world::block::property(target_state, "honey_level") == Some("5");
            if honey_full {
                reset_hive_after_harvest(world, front, target_state, dirty);
                let liquid = named_item_stack("honey_bottle");
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                take_liquid(world, pos, facing, container, stack, liquid, rng)
            } else if crate::world::fluid::fluid_of_state_or_waterlogged(target_state)
                == Some(FluidKind::Water)
            {
                let liquid = named_item_stack("potion");
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                take_liquid(world, pos, facing, container, stack, liquid, rng)
            } else {
                // `GlassBottle` est un `OptionalDispenseItemBehavior` initialisé
                // à `success = false` : `super.execute` éjecte 1 verre puis le
                // wrapper joue levelEvent 1001 (`block.dispenser.fail`).
                queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                spawn_dispensed_item(
                    world,
                    pos,
                    facing,
                    ItemStack { count: 1, ..stack },
                    rng,
                );
                consume_one(stack)
            }
        }
        Behavior::Glowstone => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_block = block_of_state(target_state);
            if crate::minecraft_data::block_name(target_block) == "respawn_anchor" {
                let charges = crate::world::block::property(target_state, "charges")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(0);
                if charges < 4 {
                    let next = (charges + 1).to_string();
                    if let Some(next_state) = crate::world::block::state_with_over(
                        target_state,
                        &[("charges", next.as_str())],
                    ) {
                        world.set_state_world(front.0, front.1, front.2, next_state);
                        dirty.push(chunk_key_of(front));
                        crate::world::game_event::emit(
                            world,
                            crate::world::game_event::GameEvent::BlockChange,
                            [
                                front.0 as f64 + 0.5,
                                front.1 as f64 + 0.5,
                                front.2 as f64 + 0.5,
                            ],
                            crate::world::game_event::GameEventContext::new(false, None),
                        );
                    }
                    queue_sound(world, front, "block.respawn_anchor.charge", 1.0, 1.0);
                    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                    consume_one(stack)
                } else {
                    // `setSuccess(false)` : rien consommé ni éjecté.
                    queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                    stack
                }
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::Shears => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_block = block_of_state(target_state);
            let honey_full = crate::world::block_entity::beehive::is_beehive_block(target_block)
                && crate::world::block::property(target_state, "honey_level") == Some("5");
            if honey_full {
                reset_hive_after_harvest(world, front, target_state, dirty);
                spawn_pop_resource(front, "honeycomb", 3, rng);
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::Shear,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, front, "block.beehive.shear", 1.0, 1.0);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                damage_one(stack)
            } else {
                // `OptionalDispenseItemBehavior` : l'échec par défaut (outil
                // conservé, son `block.dispenser.fail`) est posé ici ; la
                // demande permet à l'app de tondre un mouton de `App::mobs`
                // dans le bloc devant (`tryShearLivingEntity`) et, en cas de
                // succès, de remplacer l'échec par le son de distribution, la
                // durabilité et la laine (cf. `App::resolve_dispenser_shears`).
                world.pending_dispenser_shears.push(DispenserShearRequest {
                    dispenser: pos,
                    front,
                    slot,
                });
                queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                stack
            }
        }
        Behavior::Honeycomb => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            if let Some(waxed) = waxed_state(target_state) {
                world.set_state_world(front.0, front.1, front.2, waxed);
                dirty.push(chunk_key_of(front));
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockChange,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, front, "item.honeycomb.wax_on", 1.0, 1.0);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                consume_one(stack)
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::SplashPotion | Behavior::LingeringPotion => {
            // `ThrownPotion.setItem(stack)` : le contenu NBT de la potion
            // (`Potion`, `CustomPotionEffects`, `CustomPotionColor`) suit.
            // `AbstractProjectileDispenseBehavior` : puissance 1.1 × 1.25,
            // incertitude 6.0 × 0.5 ; `Projectile::potion` utilise 1.5 / 1.0
            // (écart documenté, comme œufs/boules de neige).
            let contents = projectile::PotionContents {
                potion: slot_meta
                    .and_then(|m| m.potion.clone())
                    .unwrap_or_default(),
                custom_effects: slot_meta
                    .map(|m| m.custom_potion_effects.clone())
                    .unwrap_or_default(),
                custom_color: slot_meta.and_then(|m| m.custom_potion_color),
                lingering: behavior_of(stack) == Behavior::LingeringPotion,
            };
            let disp = dispense_position(pos, facing);
            let mut p = projectile::Projectile::potion(
                cgmath::Point3::new(disp.x, disp.y + 0.1, disp.z),
                shoot_dir(facing),
                contents,
                Vector3::new(0.0, 0.0, 0.0),
                true,
                rng,
            );
            p.position = disp;
            projectile::spawn_projectile(p);
            queue_sound(world, pos, "block.dispenser.launch", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::ExperienceBottle => {
            let disp = dispense_position(pos, facing);
            let mut p = projectile::Projectile::thrown(
                ProjectileKind::ExperienceBottle,
                cgmath::Point3::new(disp.x, disp.y, disp.z),
                shoot_dir(facing),
                Vector3::new(0.0, 0.0, 0.0),
                true,
                rng,
            );
            p.position = disp;
            projectile::spawn_projectile(p);
            queue_sound(world, pos, "block.dispenser.launch", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::WaterPotion => {
            // `PotionUtils.getPotion(stack) != Potions.WATER` → éjection.
            let is_water = slot_meta.and_then(|m| m.potion.as_deref()) == Some("water");
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_name = crate::minecraft_data::block_name(block_of_state(target_state));
            let convertable = matches!(target_name, "dirt" | "coarse_dirt" | "rooted_dirt");
            if is_water && convertable {
                // `CONVERTABLE_TO_MUD` : terre → boue, bouteille vide, son
                // `item.bottle.empty` + levelEvent 1000 (particules SPLASH
                // non portées).
                if let Some(mud) = crate::minecraft_data::id_by_name("mud") {
                    world.set_state_world(
                        front.0,
                        front.1,
                        front.2,
                        crate::world::block::default_state(mud),
                    );
                    dirty.push(chunk_key_of(front));
                }
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::FluidPlace,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "item.bottle.empty", 1.0, 1.0);
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                named_item_stack("glass_bottle")
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::SpawnEgg => {
            // `DispenseItemBehavior.bootStrap` (œufs de spawn) :
            // `DefaultDispenseItemBehavior` surchargeant `execute` :
            // `entitytype.spawn(level, stack, null, front, DISPENSER,
            // direction != UP, false)` → `EntityType.create` pose
            // `moveTo(front.x+0.5, front.y + d0, front.z+0.5, yawAléatoire, 0)`
            // (d0 = 0 sans collision ; `getYOffset` non calculé ici), puis
            // `shrink(1)` et `gameEvent(ENTITY_PLACE, pos)` ; le wrapper joue
            // levelEvent 1000 (`DefaultDispenseItemBehavior.playSound`).
            let kind = crate::app::spawn_egg_kind(stack_name(stack));
            if let Some(kind) = kind {
                let entity_tag = slot_meta.as_ref().and_then(|m| m.entity_tag());
                let kind = crate::world::java_entity::entity_tag_mob_kind(
                    kind,
                    entity_tag.as_ref(),
                );
                let position = Vector3::new(
                    front.0 as f32 + 0.5,
                    front.1 as f32,
                    front.2 as f32 + 0.5,
                );
                let mut mob = crate::entity::mob::Mob::new(kind, position, rng);
                // `EntityType.spawn(level, itemstack, …)` → `appendCustomNameConfig` :
                // un œuf de spawn renommé transmet son nom au mob.
                if let Some(meta) = slot_meta {
                    if let Some(name) = &meta.custom_name {
                        mob.custom_name = Some(name.clone());
                    }
                }
                // `EntityType.updateCustomEntityTag` : `EntityTag` de l'œuf.
                if let Some(tag) = &entity_tag {
                    crate::world::java_entity::apply_entity_tag_to_mob(tag, &mut mob);
                }
                world.pending_dispenser_spawn_eggs.push(mob);
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::EntityPlace,
                    [
                        pos.0 as f64 + 0.5,
                        pos.1 as f64 + 0.5,
                        pos.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                consume_one(stack)
            } else {
                default_dispense(world, pos, facing, stack, rng)
            }
        }
        Behavior::Firework => {
            // `FireworkRocketEntity(level, stack, x, y, z, true)` : lancée même
            // sans NBT `Fireworks` (le constructeur ne copie la pile que si
            // elle a un tag ; `Flight` absent = 0 → durée 10 + rand(6) +
            // rand(7)). Le bug Vanilla `x, y, x` du constructeur est sans
            // effet : `setEntityPokingOutOfBlock` puis `shoot` écrasent
            // position et vélocité avant `addFreshEntity`.
            let fireworks = slot_meta.and_then(|m| m.fireworks.clone());
            let width = ProjectileKind::FireworkRocket.width();
            let height = ProjectileKind::FireworkRocket.height();
            let center = Vector3::new(
                pos.0 as f32 + 0.5,
                pos.1 as f32 + 0.5,
                pos.2 as f32 + 0.5,
            );
            let d = facing.offset();
            let poke = 0.500_009_999_999_747_4_f32;
            let fw_pos = Vector3::new(
                center.x + d.0 as f32 * (poke - width / 2.0),
                center.y + d.1 as f32 * (poke - height / 2.0) - height / 2.0,
                center.z + d.2 as f32 * (poke - width / 2.0),
            );
            let d_vec = Vector3::new(d.0 as f32, d.1 as f32, d.2 as f32);
            // `firework_from_player` pose `shotAtAngle = true`, la durée de
            // vie Vanilla et `fireworks` ; on remplace ensuite position et
            // vélocité par celles du dispenseur (`shoot(dir, 0.5, 1.0)` avec
            // le PRNG de l'entité, comme `Projectile.shoot`).
            let mut p = projectile::Projectile::firework_from_player(
                cgmath::Point3::new(fw_pos.x, fw_pos.y + 0.15, fw_pos.z),
                d_vec,
                fireworks,
                rng,
            );
            let v = shoot_vector(facing, 0.5, 1.0, &mut p.rng);
            p.position = fw_pos;
            p.prev_position = fw_pos;
            p.owner_pos = center;
            p.velocity = v;
            p.yaw = v.x.atan2(v.z).to_degrees();
            p.prev_yaw = p.yaw;
            let horiz = (v.x * v.x + v.z * v.z).sqrt();
            p.pitch = v.y.atan2(horiz).to_degrees();
            p.prev_pitch = p.pitch;
            projectile::spawn_projectile(p);
            // `levelEvent(1004)` : `SoundEvents.FIREWORK_ROCKET_SHOOT`.
            queue_sound(world, pos, "entity.firework_rocket.shoot", 1.0, 1.2);
            consume_one(stack)
        }
        Behavior::FireCharge => {
            // `new SmallFireball(level, x, y, z, triangle(dir, 0.11485))` :
            // position `getDispensePosition + 0.3 × dir`, puissance normalisée
            // × 0.1 (constructeur `AbstractHurtingProjectile`).
            let disp = dispense_position(pos, facing);
            let d = facing.offset();
            let x = disp.x + d.0 as f32 * 0.3;
            let y = disp.y + d.1 as f32 * 0.3;
            let z = disp.z + d.2 as f32 * 0.3;
            let dev = 0.114_850_000_000_000_01_f32;
            let d3 = projectile::triangle(rng, d.0 as f32, dev);
            let d4 = projectile::triangle(rng, d.1 as f32, dev);
            let d5 = projectile::triangle(rng, d.2 as f32, dev);
            let mut p = projectile::Projectile::small_fireball_from_mob(
                Vector3::new(x, y, z),
                d3,
                d4,
                d5,
                rng,
            );
            p.position = Vector3::new(x, y, z);
            p.prev_position = p.position;
            p.owner_pos = p.position;
            projectile::spawn_projectile(p);
            // `levelEvent(1018)` : `SoundEvents.BLAZE_SHOOT`, volume 2.0,
            // pitch `(rand − rand) × 0.2 + 1.0` (calcul client Vanilla).
            let pitch = (rand01(rng) - rand01(rng)) * 0.2 + 1.0;
            queue_sound(world, pos, "entity.blaze.shoot", 2.0, pitch);
            consume_one(stack)
        }
        Behavior::Boat(kind, chest) => {
            // `BoatDispenseItemBehavior.execute` : d0 = 0.5625 + largeur/2
            // (1.25), y = source.y + stepY × 1.125.
            let d = facing.offset();
            let d0 = 0.5625 + crate::world::vehicle::BOAT_WIDTH as f64 / 2.0;
            let x = pos.0 as f64 + 0.5 + d.0 as f64 * d0;
            let y = pos.1 as f64 + 0.5 + d.1 as f64 * 1.125;
            let z = pos.2 as f64 + 0.5 + d.2 as f64 * d0;
            let front_state = world.get_state_world(front.0, front.1, front.2);
            let d4 = if is_water_state(front_state) {
                1.0
            } else {
                let below = world.get_state_world(front.0, front.1 - 1, front.2);
                if !crate::world::block::is_air_state(front_state)
                    || !is_water_state(below)
                {
                    return default_dispense(world, pos, facing, stack, rng);
                }
                0.0
            };
            let position = Vector3::new(x as f32, (y + d4) as f32, z as f32);
            let mut boat = if chest {
                Boat::with_chest(kind, position)
            } else {
                Boat::new(kind, position)
            };
            // `boat.setYRot(direction.toYRot())` → lacet moteur.
            boat.yaw = java_yaw_to_engine(direction_to_y_rot(facing));
            world.pending_dispenser_boats.push(boat);
            queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::ArmorStand => {
            // `EntityType.ARMOR_STAND.spawn(... DISPENSER, false, false)` :
            // centre du bloc devant, pas de décalage Y, yaw = direction.toYRot.
            let yaw = java_yaw_to_engine(direction_to_y_rot(facing));
            let position = Vector3::new(
                front.0 as f32 + 0.5,
                front.1 as f32,
                front.2 as f32 + 0.5,
            );
            let uuid = Some(crate::entity::new_java_uuid(rng));
            let mut stand = crate::entity::armor_stand::ArmorStand::new(position, yaw, uuid);
            stand.yaw_prev = yaw;
            // `EntityType.appendDefaultStackConfig` →
            // `appendCustomNameConfig` : `setCustomName(stack.getHoverName())`
            // si l'item porte un nom personnalisé (`EntityTag` NBT non
            // modélisé, cf. en-tête).
            stand.custom_name = slot_meta.and_then(|m| m.custom_name.clone());
            world.pending_dispenser_armor_stands.push(stand);
            queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::Minecart(kind) => {
            // `MinecartItem.DISPENSE_ITEM_BEHAVIOR` : source = centre du bloc.
            let d = facing.offset();
            let x = pos.0 as f64 + 0.5 + d.0 as f64 * 1.125;
            let y = pos.1 as f64 + d.1 as f64;
            let z = pos.2 as f64 + 0.5 + d.2 as f64 * 1.125;
            let front_state = world.get_state_world(front.0, front.1, front.2);
            let front_name =
                crate::minecraft_data::block_name(block_of_state(front_state));
            let d3 = if is_rail_name(front_name) {
                if rail_is_ascending(front_state) {
                    0.6
                } else {
                    0.1
                }
            } else {
                let below = world.get_state_world(front.0, front.1 - 1, front.2);
                let below_name = crate::minecraft_data::block_name(block_of_state(below));
                if !crate::world::block::is_air_state(front_state) || !is_rail_name(below_name)
                {
                    return default_dispense(world, pos, facing, stack, rng);
                }
                if facing != Dir::Down && rail_is_ascending(below) {
                    -0.4
                } else {
                    -0.9
                }
            };
            let mut cart = Minecart::new(
                kind,
                Vector3::new(x as f32, (y + d3) as f32, z as f32),
            );
            // `MinecartItem.DISPENSE_ITEM_BEHAVIOR` : `if
            // (stack.hasCustomHoverName()) cart.setCustomName(...)`.
            cart.custom_name = slot_meta.and_then(|m| m.custom_name.clone());
            world.pending_dispenser_minecarts.push(cart);
            queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::ArmorItem => queue_armor_dispense(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            slot_meta,
            false,
        ),
        Behavior::Head => queue_armor_dispense(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            slot_meta,
            true,
        ),
        Behavior::WitherSkull => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            if crate::world::block::is_air_state(target_state)
                && wither_skull_can_spawn_mob(world, front)
            {
                let skull = crate::minecraft_data::id_by_name("wither_skeleton_skull");
                if let Some(block) = skull {
                    let rotation = skull_rotation(facing).to_string();
                    let state = crate::world::block::state_with(
                        block,
                        &[("rotation", rotation.as_str())],
                    )
                    .unwrap_or_else(|| crate::world::block::default_state(block));
                    world.set_state_world(front.0, front.1, front.2, state);
                    // `WitherSkullBlock.setPlacedBy` crée le `SkullBlockEntity`
                    // avant `checkSpawn`.
                    super::store(
                        front,
                        super::BlockEntity::Skull(super::skull::SkullState::new()),
                    );
                    dirty.push(chunk_key_of(front));
                }
                if let Some(mob) = wither_skull_check_spawn(world, front, rng, dirty) {
                    world.pending_dispenser_pattern_mobs.push(mob);
                }
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockPlace,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                consume_one(stack)
            } else {
                queue_armor_dispense(
                    world, pos, front, facing, slot, stack, slot_meta, true,
                )
            }
        }
        Behavior::CarvedPumpkin => {
            let target_state = world.get_state_world(front.0, front.1, front.2);
            if crate::world::block::is_air_state(target_state)
                && carved_pumpkin_can_spawn_golem(world, front)
            {
                if let Some(block) = crate::minecraft_data::id_by_name("carved_pumpkin") {
                    world.set_state_world(
                        front.0,
                        front.1,
                        front.2,
                        crate::world::block::default_state(block),
                    );
                    dirty.push(chunk_key_of(front));
                }
                if let Some(mob) = carved_pumpkin_try_spawn_golem(world, front, rng, dirty) {
                    world.pending_dispenser_pattern_mobs.push(mob);
                }
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockPlace,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
                queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
                consume_one(stack)
            } else {
                queue_armor_dispense(
                    world, pos, front, facing, slot, stack, slot_meta, true,
                )
            }
        }
        Behavior::Saddle => queue_mob_equip(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            DispenserMobEquip::Saddle,
        ),
        Behavior::HorseArmor(armor) => queue_mob_equip(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            DispenserMobEquip::HorseArmor(armor),
        ),
        Behavior::Carpet(color) => queue_mob_equip(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            DispenserMobEquip::Carpet(color),
        ),
        Behavior::Chest => queue_mob_equip(
            world,
            pos,
            front,
            facing,
            slot,
            stack,
            DispenserMobEquip::Chest,
        ),
        Behavior::ShulkerBox => {
            // `ShulkerBoxDispenseBehavior.execute` : `BlockItem.place(new
            // DirectionalPlaceContext(level, front, facing, stack,
            // direction1))` avec `direction1 = level.isEmptyBlock(front.below())
            // ? facing : Direction.UP`. `getClickedPos()` = front,
            // `canPlace()` exige que le bloc devant soit remplaçable,
            // `ShulkerBoxBlock.getStateForPlacement` oriente `facing` sur
            // `getClickedFace()` (= direction1). Le succès est
            // `consumesAction()` : échec = pile conservée + son fail.
            let Some(block_id) =
                crate::world::block_entity::shulker_box::shulker_box_block_of_stack(stack)
            else {
                return default_dispense(world, pos, facing, stack, rng);
            };
            let target_state = world.get_state_world(front.0, front.1, front.2);
            let target_block = block_of_state(target_state);
            let replaceable = crate::world::block::is_air_state(target_state)
                || crate::minecraft_data::block_by_id(target_block)
                    .map(|b| b.is_replaceable())
                    .unwrap_or(false);
            if !replaceable {
                // `OptionalDispenseItemBehavior` en échec : `setSuccess(false)`,
                // la pile reste dans le distributeur et joue `fail`.
                queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
                return stack;
            }
            let below_empty = crate::world::block::is_air_state(world.get_state_world(
                front.0,
                front.1 - 1,
                front.2,
            ));
            let place_facing = if below_empty { facing.name() } else { "up" };
            let state = crate::world::block::state_with(
                block_id,
                &[("facing", place_facing)],
            )
            .unwrap_or_else(|| crate::world::block::default_state(block_id));
            world.set_state_world(front.0, front.1, front.2, state);
            dirty.push(chunk_key_of(front));
            // `BlockItem.updateCustomBlockEntityTag` + `ShulkerBoxBlock.setPlacedBy` :
            // restaure le contenu (`BlockEntityTag.Items`) et le nom de la pile.
            let mut shulker = crate::world::block_entity::ShulkerBoxState::new();
            let mut metas = vec![None; crate::world::block_entity::SHULKER_BOX_SLOTS];
            crate::world::block_entity::shulker_box::apply_item_meta_to_state(
                slot_meta,
                &mut shulker,
                &mut metas,
            );
            super::store(front, BlockEntity::ShulkerBox(shulker));
            crate::container::store_block_entity_meta(front, metas);
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::BlockPlace,
                [
                    front.0 as f64 + 0.5,
                    front.1 as f64 + 0.5,
                    front.2 as f64 + 0.5,
                ],
                crate::world::game_event::GameEventContext::new(false, Some(state)),
            );
            // `BlockItem.place` : `playSound(null, blockpos, placeSound,
            // BLOCKS, (SoundType.volume + 1) / 2, SoundType.pitch * 0.8)` —
            // `ShulkerBoxBlock` garde `SoundType.STONE` (volume 1, pitch 1) :
            // `block.stone.place` 1.0 / 0.8.
            queue_sound(world, front, "block.stone.place", 1.0, 0.8);
            // `OptionalDispenseItemBehavior` succès → levelEvent 1000.
            queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
            consume_one(stack)
        }
        Behavior::Default => default_dispense(world, pos, facing, stack, rng),
    }
}

/// `DropperBlock.dispenseFrom` : insertion directe dans le conteneur devant
/// (`HopperBlockEntity.addItem`), sinon `DefaultDispenseItemBehavior`.
fn dropper_dispense(
    world: &mut World,
    pos: Pos,
    facing: Dir,
    stack: ItemStack,
    slot_meta: Option<&crate::minecraft_data::ItemMeta>,
    rng: &mut u32,
) -> ItemStack {
    let front = offset(pos, facing);
    // Alambic devant : `BrewingStandBlockEntity` est un `WorldlyContainer`
    // hors registre générique ; `DropperBlock.dispenseFrom` passe la face
    // opposée au `facing` du goutteur (`getSlotsForFace`).
    if crate::container::brewing::is_brewing_stand_block(
        world.get_block_world(front.0, front.1, front.2),
    ) {
        use crate::container::brewing;
        let slots: &[usize] = match facing {
            Dir::Down => &brewing::SLOTS_FOR_UP,
            Dir::Up => &brewing::SLOTS_FOR_DOWN,
            _ => &brewing::SLOTS_FOR_SIDES,
        };
        let mut state = brewing::state_at(front).unwrap_or_default();
        if brewing::insert_item_into_slots(
            &mut state,
            slots,
            ItemStack { count: 1, ..stack },
            slot_meta,
        ) {
            brewing::store_state(front, state);
            return consume_one(stack);
        }
        // Conteneur présent mais refus : la pile reste dans le goutteur
        // (aucun repli sur `DefaultDispenseItemBehavior`).
        return stack;
    }
    if insert_one_into(world, front, ItemStack { count: 1, ..stack }) {
        // `DropperBlock.dispenseFrom` : l'insertion dans un conteneur
        // n'appelle pas de `DispenseItemBehavior` → ni levelEvent 1000/2000.
        return consume_one(stack);
    }
    // Repli `DefaultDispenseItemBehavior` (éjection) : son 1000 + animation
    // levelEvent 2000.
    queue_level_event(
        world,
        DispenserLevelEvent::DispenserAnimation { pos, facing },
    );
    default_dispense(world, pos, facing, stack, rng)
}

/// `DefaultDispenseItemBehavior.execute` : retire **1** item de la pile et le
/// jette devant (`spawnItem`).
fn default_dispense(
    world: &mut World,
    pos: Pos,
    facing: Dir,
    stack: ItemStack,
    rng: &mut u32,
) -> ItemStack {
    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
    spawn_dispensed_item(world, pos, facing, ItemStack { count: 1, ..stack }, rng);
    consume_one(stack)
}

/// Construit l'entité d'item éjectée par `DefaultDispenseItemBehavior`
/// (`spawnItem`) sans la pousser dans le registre : utilisé par le module et
/// par l'app pour résoudre une éjection différée (armures/montures).
pub fn make_dispensed_item(
    pos: Pos,
    facing: Dir,
    one: ItemStack,
    rng: &mut u32,
) -> ItemEntity {
    let d = facing.offset();
    let (dx, dy, dz) = (d.0 as f32, d.1 as f32, d.2 as f32);
    let position = dispense_position(pos, facing);
    // `Direction.Axis.Y` : −0.125, sinon −0.15625.
    let y = if dy != 0.0 {
        position.y - 0.125
    } else {
        position.y - 0.15625
    };

    // Résolution item/rendu comme `App::drop_block_entity_stack` : l'entité
    // porte l'id d'item et l'id de bloc visuel.
    let (item_id, block_id) = if one.item {
        let name = crate::minecraft_data::item_name_by_id(one.id as u32).unwrap_or("");
        (one.id, crate::container::furnace::visual_block(name))
    } else {
        (
            crate::minecraft_data::item_for_block(one.id).unwrap_or(one.id),
            one.id,
        )
    };
    let mut ent = ItemEntity::spawn_item(
        item_id,
        block_id,
        one.count as u32,
        pos.0,
        pos.1,
        pos.2,
        rng,
    );
    ent.position = Vector3::new(position.x, y, position.z);
    ent.prev_position = ent.position;
    let d3 = rand01(rng) * 0.1 + 0.2;
    let deviation = 0.017_227_5 * 6.0;
    ent.velocity = Vector3::new(
        projectile::triangle(rng, dx * d3, deviation),
        projectile::triangle(rng, 0.2, deviation),
        projectile::triangle(rng, dz * d3, deviation),
    );
    ent
}

/// `DefaultDispenseItemBehavior.spawnItem` : entité d'item à la position de
/// distribution (`getDispensePosition` = centre + 0.7 × `facing`), vélocité
/// `triangle` (0.2 horizontal, 6 points de dispersion verticale).
fn spawn_dispensed_item(world: &mut World, pos: Pos, facing: Dir, one: ItemStack, rng: &mut u32) {
    let ent = make_dispensed_item(pos, facing, one, rng);
    DISPENSED_ITEMS.with(|slot| slot.borrow_mut().push(ent));
    let _ = world;
}

/// File une demande d'équipement d'armure/tête (`ArmorItem.dispenseArmor`).
/// Le slot du distributeur n'est pas modifié ici : l'app consomme (ou éjecte)
/// à la résolution. En mode `optional` (`OptionalDispenseItemBehavior`), le
/// son d'échec est déjà en file et sera remplacé par `dispense` au succès.
fn queue_armor_dispense(
    world: &mut World,
    pos: Pos,
    front: Pos,
    facing: Dir,
    slot: usize,
    stack: ItemStack,
    slot_meta: Option<&ItemMeta>,
    optional: bool,
) -> ItemStack {
    let equip_slot = equip_slot_for_name(stack_name(stack));
    let equip_sound = equip_sound_for_name(stack_name(stack));
    let request = DispenserArmorRequest {
        dispenser: pos,
        front,
        facing,
        slot,
        item: ItemStack { count: 1, ..stack },
        meta: slot_meta.cloned(),
        equip_slot,
        optional,
        equip_sound,
    };
    // Miroir module pour les mobs (`App::mobs`) ; l'app résout la demande
    // sur les armor stands ET les mobs (`Mob.canTakeItem` = slot vide
    // && `canPickUpLoot`) via `pending_dispenser_armor`.
    DISPENSER_MOB_ARMOR.with(|slot| slot.borrow_mut().push(request.clone()));
    world.pending_dispenser_armor.push(request);
    if optional {
        queue_sound(world, pos, "block.dispenser.fail", 1.0, 1.0);
    } else {
        queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
    }
    stack
}

/// File une demande d'équipement de monture (selle, armure, tapis, coffre) ;
/// le son est toujours `block.dispenser.dispense` (les quatre branches
/// `OptionalDispenseItemBehavior` gardent `success = true` en éjection).
fn queue_mob_equip(
    world: &mut World,
    pos: Pos,
    front: Pos,
    facing: Dir,
    slot: usize,
    stack: ItemStack,
    action: DispenserMobEquip,
) -> ItemStack {
    world
        .pending_dispenser_mob_equip
        .push(DispenserMobEquipRequest {
            dispenser: pos,
            front,
            facing,
            slot,
            item: ItemStack { count: 1, ..stack },
            action,
        });
    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
    stack
}

/// Vrai si la case contient de l'eau (`FluidTags.WATER`, waterlogging inclus).
fn is_water_state(state: u16) -> bool {
    crate::world::fluid::fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
}

fn is_rail_name(name: &str) -> bool {
    matches!(
        name,
        "rail" | "powered_rail" | "detector_rail" | "activator_rail"
    )
}

fn rail_is_ascending(state: u16) -> bool {
    crate::world::block::property(state, "shape")
        .map(|shape| shape.starts_with("ascending_"))
        .unwrap_or(false)
}

/// `Projectile.shoot(dir, speed, inaccuracy)` : direction normalisée +
/// `triangle(0, 0.0172275 × inaccuracy)` par axe, × vitesse.
fn shoot_vector(dir: Dir, speed: f32, inaccuracy: f32, rng: &mut u32) -> Vector3<f32> {
    let d = dir.offset();
    let dirv = Vector3::new(d.0 as f32, d.1 as f32, d.2 as f32).normalize();
    let dev = projectile::SHOOT_SPREAD * inaccuracy;
    let v = (dirv
        + Vector3::new(
            projectile::triangle(rng, 0.0, dev),
            projectile::triangle(rng, 0.0, dev),
            projectile::triangle(rng, 0.0, dev),
        ))
        * speed;
    v
}

/// `DispenserBlock.getDispensePosition` : centre du bloc + 0.7 × direction.
fn dispense_position(pos: Pos, facing: Dir) -> Vector3<f32> {
    let d = facing.offset();
    Vector3::new(
        pos.0 as f32 + 0.5 + 0.7 * d.0 as f32,
        pos.1 as f32 + 0.5 + 0.7 * d.1 as f32,
        pos.2 as f32 + 0.5 + 0.7 * d.2 as f32,
    )
}

/// Direction de tir de `AbstractProjectileDispenseBehavior` :
/// `(dir.x, dir.y + 0.1, dir.z)`.
fn shoot_dir(facing: Dir) -> Vector3<f32> {
    let d = facing.offset();
    Vector3::new(d.0 as f32, d.1 as f32 + 0.1, d.2 as f32)
}

/// Position voisine (`BlockPos.relative`).
fn offset(pos: Pos, dir: Dir) -> Pos {
    let d = dir.offset();
    (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)
}

/// Consomme 1 exemplaire de la pile (la pile vidée redevient `EMPTY`).
fn consume_one(stack: ItemStack) -> ItemStack {
    if stack.count <= 1 {
        ItemStack::EMPTY
    } else {
        ItemStack {
            count: stack.count - 1,
            ..stack
        }
    }
}

/// Pile d'un **seau vide** (`new ItemStack(Items.BUCKET)`).
fn bucket_stack() -> ItemStack {
    ItemStack::new_item(crate::minecraft_data::item_id_u16("bucket").unwrap_or(0), 1)
}

// ─────────────────────────────── Seaux ───────────────────────────────────────

/// Résultat de `BucketItem.emptyContents` pour un seau de fluide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FluidEmpty {
    /// Cible non remplaçable : repli `DefaultDispenseItemBehavior` (éjection).
    Failed,
    /// Source posée dans le monde.
    Placed,
    /// Eau dans le Nether : le fluide s'évapore (`block.fire.extinguish` +
    /// 8 `LARGE_SMOKE`), sans poser d'eau ; `emptyContents` renvoie `true`.
    Evaporated,
}

/// `BucketItem.emptyContents` (seaux d'eau/lave) : dans le Nether l'eau
/// s'évapore (son `block.fire.extinguish` 0.5 / `2.6 + (rand−rand)×0.8` et
/// fumée) ; ailleurs pose une source si la cible est remplaçable/waterloggable.
/// Aucun son de seau ni `gameEvent(FLUID_PLACE)` ici : ils sont émis par
/// l'appelant (`BucketItem.playEmptySound` / `MobBucketItem.playEmptySound`).
fn empty_fluid_bucket(
    world: &mut World,
    target: Pos,
    kind: FluidKind,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> FluidEmpty {
    if world.dimension == Dimension::Nether && kind == FluidKind::Water {
        // `BucketItem.emptyContents` : branche `ultraWarm() && WATER`.
        let pitch = 2.6 + (rand01(rng) - rand01(rng)) * 0.8;
        queue_sound(world, target, "block.fire.extinguish", 0.5, pitch);
        let mut visual = visual_seed(target, 0x4556_4150);
        for _ in 0..8 {
            let p = [
                target.0 as f32 + rand01(&mut visual),
                target.1 as f32 + rand01(&mut visual),
                target.2 as f32 + rand01(&mut visual),
            ];
            queue_particle(
                world,
                DispenserParticle {
                    kind: DispenserParticleKind::LargeSmoke,
                    position: p,
                    velocity: [0.0, 0.0, 0.0],
                },
            );
        }
        return FluidEmpty::Evaporated;
    }
    if place_fluid(world, target, kind, dirty) {
        FluidEmpty::Placed
    } else {
        FluidEmpty::Failed
    }
}

/// `BucketItem.emptyContents` / `LiquidBlockContainer.placeLiquid` : pose la
/// source du fluide si la cible est remplaçable (`canBeReplaced(Fluid)` =
/// `replaceable || !isSolid`), ou remplit un bloc waterloggable (`water`).
fn place_fluid(world: &mut World, target: Pos, kind: FluidKind, dirty: &mut Vec<ChunkKey>) -> bool {
    let state = world.get_state_world(target.0, target.1, target.2);
    let block = block_of_state(state);
    // `block instanceof LiquidBlockContainer && content == WATER` :
    // `SimpleWaterloggedBlock.canPlaceLiquid` = `waterlogged == false`.
    if kind == FluidKind::Water
        && crate::world::fluid::has_waterlogged_property(state)
    {
        if crate::world::block::waterlog::waterlogged(state) == Some(false) {
            let keys = crate::world::block::waterlog::set_waterlogged(world, target, true);
            if keys.is_empty() {
                return false;
            }
            for key in keys {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
            return true;
        }
        return false;
    }
    // `BlockBehaviour.BlockStateBase.canBeReplaced(Fluid)` :
    // `state.canBeReplaced() || !state.isSolid()`.
    let can_replace = is_air_state(state)
        || is_replaceable_block(block)
        || !crate::world::chunk::Chunk::is_solid(block);
    if !can_replace {
        return false;
    }
    // `BucketItem.emptyContents` : `if (flag && !blockstate.liquid())
    // destroyBlock(pos, true)` → butin du bloc non liquide remplacé
    // (`pending_piston_drops` → `spawn_drops_state`) + levelEvent 2001
    // (`BlockBreak` : particules/son de casse).
    if !crate::world::block::is_air_state(state) && fluid_of_state(state).is_none() {
        world.pending_piston_drops.push((target, state));
        queue_level_event(
            world,
            DispenserLevelEvent::BlockBreak {
                pos: target,
                state,
            },
        );
    }
    world.set_state_world(target.0, target.1, target.2, fluid_source_state(kind));
    if !dirty.contains(&chunk_key_of(target)) {
        dirty.push(chunk_key_of(target));
    }
    true
}

/// `BlockState.canBeReplaced` approximé par le tag `REPLACEABLE` des données
/// (`BlockInfo::is_replaceable`, cf. `minecraft_data::is_replaceable`).
fn is_replaceable_block(block: u16) -> bool {
    crate::minecraft_data::block_by_id(block)
        .map(|b| b.is_replaceable())
        .unwrap_or(false)
}

/// `BucketPickup.pickupBlock` (seau vide) : eau/lave sources
/// (`LiquidBlock`), `bubble_column`, `powder_snow` (`PowderSnowBlock` :
/// levelEvent 2001) et blocs `SimpleWaterloggedBlock` (`waterlogged=false`).
/// Retourne le nom d'item du seau plein correspondant.
fn bucket_pickup(world: &mut World, target: Pos, dirty: &mut Vec<ChunkKey>) -> Option<&'static str> {
    let state = world.get_state_world(target.0, target.1, target.2);
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "powder_snow" {
        // `PowderSnowBlock.pickupBlock` : air + `levelEvent(2001, pos,
        // Block.getId(state))` (particules/son de casse de la poudreuse).
        world.set_state_world(
            target.0,
            target.1,
            target.2,
            crate::world::chunk::BLOCK_AIR,
        );
        if !dirty.contains(&chunk_key_of(target)) {
            dirty.push(chunk_key_of(target));
        }
        queue_level_event(
            world,
            DispenserLevelEvent::BlockBreak {
                pos: target,
                state,
            },
        );
        return Some("powder_snow_bucket");
    }
    if name == "bubble_column" {
        world.set_state_world(
            target.0,
            target.1,
            target.2,
            crate::world::chunk::BLOCK_AIR,
        );
        if !dirty.contains(&chunk_key_of(target)) {
            dirty.push(chunk_key_of(target));
        }
        return Some("water_bucket");
    }
    if let Some(kind) = fluid_of_state(state) {
        if !state_is_source(state) {
            return None;
        }
        world.set_state_world(
            target.0,
            target.1,
            target.2,
            crate::world::chunk::BLOCK_AIR,
        );
        if !dirty.contains(&chunk_key_of(target)) {
            dirty.push(chunk_key_of(target));
        }
        return Some(match kind {
            FluidKind::Water => "water_bucket",
            FluidKind::Lava => "lava_bucket",
        });
    }
    // `SimpleWaterloggedBlock.pickupBlock` : `waterlogged=false`, le bloc
    // hôte reste (sauf cas `!canSurvive` non modélisé, documenté).
    if crate::world::block::waterlog::waterlogged(state) == Some(true) {
        let keys = crate::world::block::waterlog::set_waterlogged(world, target, false);
        if keys.is_empty() {
            return None;
        }
        for key in keys {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
        return Some("water_bucket");
    }
    None
}

/// Repli `DefaultDispenseItemBehavior.dispense` appelé **à l'intérieur** d'un
/// comportement (seau plein ajouté à un distributeur plein) : son 1000 +
/// animation 2000 supplémentaires, puis éjection d'un exemplaire.
fn overflow_dispense(
    world: &mut World,
    pos: Pos,
    facing: Dir,
    item: ItemStack,
    rng: &mut u32,
) {
    queue_sound(world, pos, "block.dispenser.dispense", 1.0, 1.0);
    queue_level_event(
        world,
        DispenserLevelEvent::DispenserAnimation { pos, facing },
    );
    spawn_dispensed_item(world, pos, facing, item, rng);
}

// ──────────────────────────── Poudre d'os ────────────────────────────────────

/// `BoneMealItem.growCrop(item, level, pos) || growWaterPlant(item, level,
/// pos, null)` (comportement du distributeur) : retourne `true` si la poudre
/// est consommée par la branche `BonemealableBlock` ou par `growWaterPlant`.
fn bonemeal_action(
    world: &mut World,
    target: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    if grow_crop(world, target, rng, dirty) {
        return true;
    }
    grow_water_plant(world, target, rng, dirty)
}

/// Résultat d'un `BoneMealItem.useOn` côté joueur : position de l'effet
/// (`levelEvent 1505`) et chunks dont un état a changé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoneMealUseResult {
    pub effect_pos: Pos,
    pub dirty: Vec<ChunkKey>,
}

/// `BoneMealItem.useOn` (clic droit joueur sur un bloc, 1.20.1) :
///   · `growCrop(item, level, clicked)` : succès → `levelEvent(1505, clicked, 0)`
///     (particules `HAPPY_VILLAGER` + son `item.bone_meal.use`) ;
///   · sinon, si `clicked` a une face pleine vers `face`
///     (`BlockState.isFaceSturdy(level, clicked, face)`), `growWaterPlant(item,
///     level, clicked + face, face)` : succès → `levelEvent(1505, pos1, 0)` ;
///   · sinon `None` (`InteractionResult.PASS` : l'item n'est pas consommé).
///
/// La consommation de la pile (`shrink(1)` hors créatif, via `setCount`
/// restauré en créatif) et la statistique `ITEM_USED` restent à l'appelant.
/// Le rayon `clicked_face` du `growWaterPlant` joueur est distingué du
/// distributeur (qui passe `null`) pour les murs de coraux (`i == 0`).
pub fn bone_meal_use_on(
    world: &mut World,
    clicked: Pos,
    face: crate::world::chunk::Face,
    rng: &mut u32,
) -> Option<BoneMealUseResult> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let effect_pos = if grow_crop(world, clicked, rng, &mut dirty) {
        clicked
    } else {
        let dir = face.normal();
        let state = world.get_state_world(clicked.0, clicked.1, clicked.2);
        if !bonemeal_face_sturdy(state, dir) {
            return None;
        }
        let target = (clicked.0 + dir.0, clicked.1 + dir.1, clicked.2 + dir.2);
        if grow_water_plant_face(world, target, rng, &mut dirty, Some(dir)) {
            target
        } else {
            return None;
        }
    };
    // `levelEvent(1505, effect_pos, 0)` : le client ajoute les particules et
    // joue le son local (`BoneMealItem.addGrowthParticles` + `BONE_MEAL_USE`).
    add_growth_particles(world, effect_pos, 0);
    queue_sound(world, effect_pos, "item.bone_meal.use", 1.0, 1.0);
    Some(BoneMealUseResult { effect_pos, dirty })
}

/// `BoneMealItem.growCrop` : si le bloc cible est un `BonemealableBlock`
/// valide, tire `isBonemealSuccess` puis appelle `performBonemeal` ; renvoie
/// `true` (l'item est consommé par l'appelant) même si `isBonemealSuccess` est
/// faux, comme Vanilla. Couvre les `BonemealableBlock` à logique d'état :
/// cultures/tiges, baies sucrées, cacao, herbes hautes, fleurs hautes,
/// varech/lianes (`GrowingPlantHeadBlock`/`BodyBlock`), `CaveVines`, algue
/// marine, cornichon de mer, racines aériennes, feuilles de palétuvier,
/// pétales roses, bambou, terre enracinée.
fn grow_crop(world: &mut World, target: Pos, rng: &mut u32, dirty: &mut Vec<ChunkKey>) -> bool {
    // `SaplingBlock` / `MangrovePropaguleBlock` : logique de pousse dans
    // `block::sapling::try_bonemeal` (stage 0→1, puis feature d'arbre).
    if let Some(result) =
        crate::world::block::sapling::try_bonemeal(world, target, rng, dirty)
    {
        return result;
    }
    let state = world.get_state_world(target.0, target.1, target.2);
    if !is_bonemealable(state) {
        return false;
    }
    if !bonemealable_is_valid(world, target, state) {
        return false;
    }
    if bonemealable_is_success(world, state, rng) {
        bonemealable_perform(world, target, state, rng, dirty);
    }
    true
}

fn is_bonemealable(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    crate::world::block::crops::crop_max_age(name).is_some()
        || matches!(
            name,
            "sweet_berry_bush"
                | "cocoa"
                | "seagrass"
                | "sea_pickle"
                | "kelp"
                | "kelp_plant"
                | "twisting_vines"
                | "twisting_vines_plant"
                | "weeping_vines"
                | "weeping_vines_plant"
                | "cave_vines"
                | "cave_vines_plant"
                | "grass"
                | "fern"
                | "sunflower"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "rooted_dirt"
                | "mangrove_leaves"
                | "pink_petals"
                | "bamboo_sapling"
                | "bamboo"
                | "azalea"
                | "flowering_azalea"
                | "brown_mushroom"
                | "red_mushroom"
                | "crimson_fungus"
                | "warped_fungus"
                | "moss_block"
                | "grass_block"
                | "crimson_nylium"
                | "warped_nylium"
                | "glow_lichen"
                | "small_dripleaf"
                | "big_dripleaf"
                | "big_dripleaf_stem"
                | "pitcher_crop"
        )
}

fn bonemeal_age(state: u16) -> Option<u32> {
    property(state, "age").and_then(|v| v.parse::<u32>().ok())
}

fn bonemeal_set_state(world: &mut World, pos: Pos, state: u16, dirty: &mut Vec<ChunkKey>) {
    world.set_state_world(pos.0, pos.1, pos.2, state);
    let key = chunk_key_of(pos);
    if !dirty.contains(&key) {
        dirty.push(key);
    }
}

/// `setBlock(..., 2)` (sans notification de voisinage) pour les écritures
/// intermédiaires de `PitcherCropBlock.grow` : la moitié basse passée à
/// l'âge 3 ne doit pas être retirée par son `updateShape` avant la pose de la
/// moitié haute.
fn bonemeal_set_state_no_update(
    world: &mut World,
    pos: Pos,
    state: u16,
    dirty: &mut Vec<ChunkKey>,
) {
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        let key = chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
}

fn is_water_block(state: u16) -> bool {
    crate::minecraft_data::block_name(block_of_state(state)) == "water"
}

fn is_coral_block_name(name: &str) -> bool {
    name.ends_with("_coral_block")
}

/// `BlockUtil.getTopConnectedBlock(level, pos, bodyBlock, growthDirection,
/// headBlock)` : avance d'une case dans `dir` tant que le bloc est
/// `body_name`, puis retourne la position si le bloc est `head_name`.
fn plant_head_pos(
    world: &World,
    pos: Pos,
    body_name: &str,
    dir: (i32, i32, i32),
    head_name: &str,
) -> Option<Pos> {
    let mut cur = pos;
    for _ in 0..384 {
        cur = (cur.0 + dir.0, cur.1 + dir.1, cur.2 + dir.2);
        let name = crate::minecraft_data::block_name(block_of_state(
            world.get_state_world(cur.0, cur.1, cur.2),
        ));
        if name == body_name {
            continue;
        }
        return (name == head_name).then_some(cur);
    }
    None
}

/// `NetherVines.getBlocksToGrowWhenBonemealed` :
/// `for (i = 0; random.nextDouble() < d0; i++) d0 *= 0.826;`.
fn nether_vines_growth(rng: &mut u32) -> u32 {
    let mut d0 = 1.0f64;
    let mut i = 0u32;
    while (rand01(rng) as f64) < d0 {
        i += 1;
        d0 *= 0.826;
    }
    i
}

/// `GrowingPlantHeadBlock.performBonemeal` : remplace la tête courante par
/// son corps (`getBodyBlock().defaultBlockState()`) et pousse jusqu'à
/// `blocks_to_grow` têtes (âge `min(age+1, 25)` incrémenté), tant que la case
/// suivante est `can_grow_into` (eau pour le varech, air pour les lianes).
fn grow_plant_head(
    world: &mut World,
    head_pos: Pos,
    head_state: u16,
    body_name: &str,
    dir: (i32, i32, i32),
    blocks_to_grow: u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let Some(body_id) = crate::minecraft_data::id_by_name(body_name) else {
        return;
    };
    let body_state = default_state(body_id);
    let base_age = bonemeal_age(head_state).unwrap_or(0);
    let mut age = (base_age + 1).min(25);
    let mut positions: Vec<(Pos, u32)> = Vec::new();
    let mut cur = (head_pos.0 + dir.0, head_pos.1 + dir.1, head_pos.2 + dir.2);
    for _ in 0..blocks_to_grow {
        let st = world.get_state_world(cur.0, cur.1, cur.2);
        let can_grow = if body_name == "kelp_plant" {
            is_water_block(st)
        } else {
            is_air_state(st)
        };
        if !can_grow {
            break;
        }
        positions.push((cur, age));
        cur = (cur.0 + dir.0, cur.1 + dir.1, cur.2 + dir.2);
        age = (age + 1).min(25);
    }
    if positions.is_empty() {
        return;
    }
    // La tête d'origine devient le corps (updateShape Vanilla).
    bonemeal_set_state(world, head_pos, body_state, dirty);
    let last = positions.len() - 1;
    for (i, (pos, age_i)) in positions.into_iter().enumerate() {
        if i == last {
            let age_text = age_i.to_string();
            if let Some(next) =
                crate::world::block::state_with_over(head_state, &[("age", age_text.as_str())])
            {
                bonemeal_set_state(world, pos, next, dirty);
            }
        } else {
            bonemeal_set_state(world, pos, body_state, dirty);
        }
    }
}

fn seagrass_bonemeal(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) {
    // `SeagrassBlock.performBonemeal` : si le bloc au-dessus est de l'eau,
    // remplace l'algue par `tall_seagrass` bas + haut.
    let above = (pos.0, pos.1 + 1, pos.2);
    if !is_water_block(world.get_state_world(above.0, above.1, above.2)) {
        return;
    }
    let Some(tall) = crate::minecraft_data::id_by_name("tall_seagrass") else {
        return;
    };
    let Some(lower) = crate::world::block::state_with(tall, &[("half", "lower")]) else {
        return;
    };
    let Some(upper) = crate::world::block::state_with(tall, &[("half", "upper")]) else {
        return;
    };
    bonemeal_set_state(world, pos, lower, dirty);
    bonemeal_set_state(world, above, upper, dirty);
}

fn bonemeal_state_at(world: &World, pos: Pos) -> u16 {
    world.get_state_world(pos.0, pos.1, pos.2)
}

fn bonemeal_is_air(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    matches!(name, "air" | "cave_air" | "void_air")
}

/// `Direction.values()` 1.20.1 : DOWN, UP, NORTH, SOUTH, WEST, EAST.
const BONEMEAL_DIRECTIONS: [(&str, (i32, i32, i32)); 6] = [
    ("down", (0, -1, 0)),
    ("up", (0, 1, 0)),
    ("north", (0, 0, -1)),
    ("south", (0, 0, 1)),
    ("west", (-1, 0, 0)),
    ("east", (1, 0, 0)),
];

fn direction_opposite(dir: &str) -> &'static str {
    match dir {
        "down" => "up",
        "up" => "down",
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

fn horizontal_facing_from_axis(x: i32, z: i32) -> &'static str {
    match (x, z) {
        (0, -1) => "north",
        (1, 0) => "east",
        (0, 1) => "south",
        (-1, 0) => "west",
        _ => "north",
    }
}

fn face_of_direction(axis_dir: (i32, i32, i32)) -> crate::world::chunk::Face {
    match axis_dir {
        (0, -1, 0) => crate::world::chunk::Face::Down,
        (0, 1, 0) => crate::world::chunk::Face::Up,
        (0, 0, -1) => crate::world::chunk::Face::North,
        (0, 0, 1) => crate::world::chunk::Face::South,
        (-1, 0, 0) => crate::world::chunk::Face::West,
        _ => crate::world::chunk::Face::East,
    }
}

/// `BlockState.isFaceSturdy(level, pos, face)` approximé par la forme de
/// collision de l'état (faces pleines), comme les autres modules de blocs.
fn bonemeal_face_sturdy(state: u16, axis_dir: (i32, i32, i32)) -> bool {
    crate::world::block_model::is_face_full(
        crate::physics::collision::block_collision_boxes_for_state(state),
        face_of_direction(axis_dir),
    )
}

/// `BlockState.isCollisionShapeFullBlock(level, pos)` : boîte(s) de collision
/// couvrant exactement le cube unité.
fn bonemeal_collision_full(state: u16) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    boxes.iter().any(|b| {
        b.len() == 6
            && b[0].abs() < 1e-4
            && b[1].abs() < 1e-4
            && b[2].abs() < 1e-4
            && (b[3] - 1.0).abs() < 1e-4
            && (b[4] - 1.0).abs() < 1e-4
            && (b[5] - 1.0).abs() < 1e-4
    })
}

/// Vrai si `state` est une source d'eau (fluide `WATER`, quantité 8, non
/// descendante) : `FluidState.isSource()` / `isSourceOfType(Fluids.WATER)`.
fn bonemeal_water_source(state: u16) -> bool {
    fluid_of_state(state) == Some(FluidKind::Water)
        && state_amount(state) == 8
        && !crate::world::fluid::state_is_falling(state)
}

/// Feature configurée par nom (`ConfiguredFeature` Vanilla). Le registre du
/// générateur courant ne charge que les features des biomes de la dimension
/// courante ; une poudre d'os sur un bloc du Nether placé dans l'Overworld
/// (crimson/warped fungus, nylium) doit néanmoins trouver sa feature : repli
/// sur les registres Nether puis End (toujours les mêmes JSON embarqués).
fn bonemeal_feature(world: &World, name: &str) -> Option<Rc<ConfiguredFeature>> {
    let seed = world.generator.seed();
    let current = crate::world::gen::world_gen_rc_dim(seed, world.dimension)?;
    if let Some(feature) = current.features.configured_all.get(name) {
        return Some(feature.clone());
    }
    for dimension in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
        if dimension == world.dimension {
            continue;
        }
        let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
            continue;
        };
        if let Some(feature) = generator.features.configured_all.get(name) {
            return Some(feature.clone());
        }
    }
    None
}

fn place_bonemeal_feature(
    world: &mut World,
    origin: Pos,
    feature: &ConfiguredFeature,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    let seed = world.generator.seed();
    match crate::world::block::sapling::place_configured_feature_3x3(
        world, origin, feature, seed,
    ) {
        Some(keys) => {
            for key in keys {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
            true
        }
        None => false,
    }
}

fn place_bonemeal_inline(
    world: &mut World,
    origin: Pos,
    inline: &InlineFeature,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    let seed = world.generator.seed();
    match crate::world::block::sapling::place_inline_feature_3x3(
        world, origin, inline, seed,
    ) {
        Some(keys) => {
            for key in keys {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
            true
        }
        None => false,
    }
}

/// `AbstractTreeGrower.growTree`/`MushroomBlock.growMushroom` : retire le bloc
/// (`original`), pose la feature à sa place, restaure `original` en cas
/// d'échec.
fn grow_feature_replacing_block(
    world: &mut World,
    pos: Pos,
    original: u16,
    feature: &ConfiguredFeature,
    dirty: &mut Vec<ChunkKey>,
) {
    bonemeal_set_state(world, pos, crate::world::chunk::BLOCK_AIR, dirty);
    if !place_bonemeal_feature(world, pos, feature, dirty) {
        bonemeal_set_state(world, pos, original, dirty);
    }
}

/// `AzaleaTreeGrower` / `MushroomBlock` feature name → feature du registre.
fn simple_bonemeal_feature(
    world: &mut World,
    pos: Pos,
    original: u16,
    feature_name: &str,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    let Some(feature) = bonemeal_feature(world, feature_name) else {
        return false;
    };
    grow_feature_replacing_block(world, pos, original, &feature, dirty);
    true
}

/// Dérive `moss_patch_bonemeal` de `moss_patch` (seuls 3 champs diffèrent dans
/// les JSON 1.20.1 : `vegetation_chance` 0.8→0.6, `xz_radius` 4..7→1..2,
/// `extra_edge_column_chance` 0.3→0.75).
fn moss_patch_bonemeal_feature(world: &World) -> Option<ConfiguredFeature> {
    let base = bonemeal_feature(world, "minecraft:moss_patch")?;
    match &*base {
        ConfiguredFeature::VegetationPatch(cfg) => {
            let mut cfg = cfg.clone();
            cfg.vegetation_chance = 0.6;
            cfg.xz_radius = IntProvider::Uniform { min: 1, max: 2 };
            cfg.extra_edge_column_chance = 0.75;
            Some(ConfiguredFeature::VegetationPatch(cfg))
        }
        _ => None,
    }
}

/// Dérive `crimson_forest_vegetation_bonemeal` /
/// `warped_forest_vegetation_bonemeal` de la feature de biome correspondante
/// (mêmes `state_provider` et poids ; seuls `spread_width`/`spread_height`
/// passent de 8/4 à 3/1).
fn nylium_vegetation_bonemeal_feature(
    world: &World,
    crimson: bool,
) -> Option<ConfiguredFeature> {
    let base_name = if crimson {
        "minecraft:crimson_forest_vegetation"
    } else {
        "minecraft:warped_forest_vegetation"
    };
    let base = bonemeal_feature(world, base_name)?;
    match &*base {
        ConfiguredFeature::NetherForestVegetation(cfg) => {
            let mut cfg = cfg.clone();
            cfg.spread_width = 3;
            cfg.spread_height = 1;
            Some(ConfiguredFeature::NetherForestVegetation(cfg))
        }
        _ => None,
    }
}

fn nether_sprouts_bonemeal_feature() -> Option<ConfiguredFeature> {
    let block = crate::minecraft_data::id_by_name("nether_sprouts")?;
    Some(ConfiguredFeature::NetherForestVegetation(
        NetherForestVegetationConfig {
            spread_width: 3,
            spread_height: 1,
            state_provider: BlockStateProvider::Simple(default_state(block)),
        },
    ))
}

fn twisting_vines_bonemeal_feature() -> ConfiguredFeature {
    ConfiguredFeature::TwistingVines(TwistingVinesConfig {
        spread_width: 3,
        spread_height: 1,
        max_height: 2,
    })
}

/// `crimson_fungus_planted`/`warped_fungus_planted` : clone de
/// `crimson_fungus`/`warped_fungus` avec `planted = true` (seule différence
/// des JSON 1.20.1).
fn fungi_planted_feature(world: &World, crimson: bool) -> Option<ConfiguredFeature> {
    let name = if crimson {
        "minecraft:crimson_fungus"
    } else {
        "minecraft:warped_fungus"
    };
    let base = bonemeal_feature(world, name)?;
    match &*base {
        ConfiguredFeature::HugeFungus(cfg) => {
            let mut cfg = cfg.clone();
            cfg.planted = true;
            Some(ConfiguredFeature::HugeFungus(cfg))
        }
        _ => None,
    }
}

/// `GrassBlock.performBonemeal` : placé avec `single_piece_of_grass` (simple
/// bloc `grass`).
fn grass_bonemeal_feature() -> Option<ConfiguredFeature> {
    let block = crate::minecraft_data::id_by_name("grass")?;
    Some(ConfiguredFeature::SimpleBlock(SimpleBlockConfig {
        to_place: BlockStateProvider::Simple(default_state(block)),
    }))
}

/// `BiomeGenerationSettings.getFlowerFeatures()` : première feature configurée
/// de type `minecraft:flower`/`no_bonemeal_flower` parmi les placed features
/// du biome (ordre des étapes Vanilla), et son `RandomPatchConfiguration.feature`
/// interne (`Holder<PlacedFeature>`). `None` si le biome n'en a pas.
///
/// Le registre de features du moteur ne conserve pas le type JSON d'origine
/// (`flower` et `random_patch` partagent `ConfiguredFeature::RandomPatch`) :
/// le type est relu dans les JSON embarqués (`placed_feature/<nom>.json` →
/// `configured_feature/<nom>.json`), mémoïsé par nom.
fn biome_flower_inline(world: &World, pos: Pos) -> Option<InlineFeature> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    fn flower_configured_name(placed_name: &str) -> Option<String> {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(cached) = guard.get(placed_name) {
                return cached.clone();
            }
        }
        let root = crate::world::gen::router::DEFAULT_DATA_ROOT;
        let short = placed_name.strip_prefix("minecraft:").unwrap_or(placed_name);
        let result = (|| -> Option<String> {
            let placed_path = format!("{root}/placed_feature/{short}.json");
            let placed_json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(placed_path).ok()?).ok()?;
            let configured_name = placed_json.get("feature")?.as_str()?.to_string();
            let short_cfg = configured_name
                .strip_prefix("minecraft:")
                .unwrap_or(&configured_name);
            let cfg_path = format!("{root}/configured_feature/{short_cfg}.json");
            let cfg_json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(cfg_path).ok()?).ok()?;
            let ty = cfg_json.get("type")?.as_str()?;
            matches!(ty, "minecraft:flower" | "minecraft:no_bonemeal_flower")
                .then_some(configured_name)
        })();
        if let Ok(mut guard) = cache.lock() {
            guard.insert(placed_name.to_string(), result.clone());
        }
        result
    }
    let biome = crate::world::block::environment::biome_at(world, pos)?;
    let generator = crate::world::gen::world_gen_rc_dim(
        world.generator.seed(),
        world.dimension,
    )?;
    for step in &biome.features {
        for placed_name in step {
            let Some(configured_name) = flower_configured_name(placed_name) else {
                continue;
            };
            let Some(feature) = generator.features.configured_all.get(&configured_name) else {
                continue;
            };
            if let ConfiguredFeature::RandomPatch(cfg) = &**feature {
                return Some(cfg.feature.clone());
            }
        }
    }
    None
}

/// `BigDripleafBlock.placeWithRandomHeight` (`Mth.nextInt(random, 2, 5)`).
fn big_dripleaf_place_with_random_height(
    world: &mut World,
    pos: Pos,
    facing: &str,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let i = 2 + rand_int(rng, 4) as i32;
    let mut blockpos = pos;
    let mut j = 0i32;
    while j < i && big_dripleaf_can_place_at(world, blockpos) {
        j += 1;
        blockpos.1 += 1;
    }
    let k = pos.1 + j - 1;
    blockpos = pos;
    while blockpos.1 < k {
        big_dripleaf_place_stem(world, blockpos, facing, dirty);
        blockpos.1 += 1;
    }
    big_dripleaf_place_leaf(world, blockpos, facing, dirty);
}

fn big_dripleaf_can_replace(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    bonemeal_is_air(state) || name == "water" || name == "small_dripleaf"
}

fn big_dripleaf_can_place_at(world: &World, pos: Pos) -> bool {
    if pos.1 < 0 || pos.1 >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
        return false;
    }
    big_dripleaf_can_replace(bonemeal_state_at(world, pos))
}

fn big_dripleaf_place_stem(
    world: &mut World,
    pos: Pos,
    facing: &str,
    dirty: &mut Vec<ChunkKey>,
) {
    let Some(id) = crate::minecraft_data::id_by_name("big_dripleaf_stem") else {
        return;
    };
    let waterlogged = if bonemeal_water_source(bonemeal_state_at(world, pos)) {
        "true"
    } else {
        "false"
    };
    if let Some(state) =
        crate::world::block::state_with(id, &[("waterlogged", waterlogged), ("facing", facing)])
    {
        bonemeal_set_state(world, pos, state, dirty);
    }
}

fn big_dripleaf_place_leaf(
    world: &mut World,
    pos: Pos,
    facing: &str,
    dirty: &mut Vec<ChunkKey>,
) {
    let Some(id) = crate::minecraft_data::id_by_name("big_dripleaf") else {
        return;
    };
    let waterlogged = if bonemeal_water_source(bonemeal_state_at(world, pos)) {
        "true"
    } else {
        "false"
    };
    if let Some(state) =
        crate::world::block::state_with(id, &[("waterlogged", waterlogged), ("facing", facing)])
    {
        bonemeal_set_state(world, pos, state, dirty);
    }
}

/// `PitcherCropBlock` : résout la moitié basse (`half=lower`) depuis `pos`
/// (la moitié haute pointe vers le bas).
fn pitcher_lower_half(world: &World, pos: Pos, state: u16) -> Option<(Pos, u16)> {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    if name != "pitcher_crop" {
        return None;
    }
    if property(state, "half") == Some("lower") {
        return Some((pos, state));
    }
    let below = (pos.0, pos.1 - 1, pos.2);
    let below_state = bonemeal_state_at(world, below);
    if crate::minecraft_data::block_name(block_of_state(below_state)) == "pitcher_crop"
        && property(below_state, "half") == Some("lower")
    {
        Some((below, below_state))
    } else {
        None
    }
}

/// `PitcherCropBlock.sufficientLight` : `getRawBrightness(pos, 0) >= 8 ||
/// canSeeSky(pos)` (lumière réelle du moteur, repli ciel/heure non éclairé).
fn pitcher_sufficient_light(world: &World, pos: Pos) -> bool {
    if crate::world::block::environment::raw_brightness_at(world, pos) >= 8 {
        return true;
    }
    // `canSeeSky(pos)` : aucune obstruction au-dessus dans la colonne.
    let mut y = pos.1 + 1;
    while y < crate::world::chunk::CHUNK_SIZE_Y as i32 {
        let state = world.get_state_world(pos.0, y, pos.2);
        if !bonemeal_is_air(state) {
            let name = crate::minecraft_data::block_name(block_of_state(state));
            if name != "pitcher_crop" {
                return false;
            }
        }
        y += 1;
    }
    true
}

fn pitcher_can_grow(world: &World, pos: Pos, state: u16, new_age: i32) -> bool {
    let age = bonemeal_age(state).unwrap_or(0) as i32;
    if age >= 4 {
        return false;
    }
    if !pitcher_sufficient_light(world, pos) {
        return false;
    }
    if new_age < 3 {
        return true;
    }
    let above = bonemeal_state_at(world, (pos.0, pos.1 + 1, pos.2));
    let name = crate::minecraft_data::block_name(block_of_state(above));
    bonemeal_is_air(above) || name == "pitcher_crop"
}

/// `PitcherCropBlock.grow(level, state, pos, 1)` : incrémente `age` (max 4) et
/// pose la moitié haute dès que l'âge atteint 3.
fn pitcher_grow(world: &mut World, pos: Pos, state: u16, dirty: &mut Vec<ChunkKey>) {
    let age = bonemeal_age(state).unwrap_or(0) as i32;
    let next_age = (age + 1).min(4);
    if !pitcher_can_grow(world, pos, state, next_age) {
        return;
    }
    let age_text = next_age.to_string();
    if let Some(lower) =
        crate::world::block::state_with_over(state, &[("age", age_text.as_str())])
    {
        bonemeal_set_state_no_update(world, pos, lower, dirty);
        if next_age >= 3 {
            let Some(block) = crate::minecraft_data::id_by_name("pitcher_crop") else {
                return;
            };
            // `DoublePlantBlock.copyWaterloggedFrom` : `pitcher_crop` 1.20.1
            // ne porte pas `waterlogged` (seulement `half`/`age`) ; on recopie
            // la propriété si elle existe sur l'état (compatible données).
            let mut props: Vec<(&str, &str)> =
                vec![("age", age_text.as_str()), ("half", "upper")];
            let waterlogged = property(state, "waterlogged").unwrap_or("false");
            if crate::world::block::state_properties(state)
                .iter()
                .any(|(n, _)| n == "waterlogged")
            {
                props.push(("waterlogged", waterlogged));
            }
            if let Some(upper) = crate::world::block::state_with(block, &props) {
                bonemeal_set_state(world, (pos.0, pos.1 + 1, pos.2), upper, dirty);
            }
        }
    }
}

/// `MultifaceBlock` / `GlowLichenBlock` : propriété booléenne d'une face.
fn multiface_has_face(state: u16, face: &str) -> bool {
    property(state, face) == Some("true")
}

/// `MultifaceSpreader` (`DefaultSpreaderConfig`) : `canAttachTo(level, face,
/// supportPos, supportState)` = face du support opposée pleine (support ou
/// collision).
fn multiface_can_attach_to(world: &World, face: &str, support_pos: Pos) -> bool {
    let support = bonemeal_state_at(world, support_pos);
    let opp = direction_opposite(face);
    let dir = BONEMEAL_DIRECTIONS
        .iter()
        .find(|(name, _)| *name == opp)
        .map(|(_, d)| *d)
        .unwrap_or((0, 1, 0));
    bonemeal_face_sturdy(support, dir)
}

/// `MultifaceBlock.isValidStateForPlacement(level, targetState, targetPos,
/// face)` pour `glow_lichen` (toutes faces supportées).
fn glow_lichen_is_valid_state_for_placement(
    world: &World,
    target_state: u16,
    target_pos: Pos,
    face: &str,
) -> bool {
    let is_glow = crate::minecraft_data::block_name(block_of_state(target_state)) == "glow_lichen";
    if is_glow && multiface_has_face(target_state, face) {
        return false;
    }
    let d = BONEMEAL_DIRECTIONS
        .iter()
        .find(|(name, _)| *name == face)
        .map(|(_, d)| *d)
        .unwrap_or((0, 1, 0));
    let support_pos = (target_pos.0 + d.0, target_pos.1 + d.1, target_pos.2 + d.2);
    multiface_can_attach_to(world, face, support_pos)
}

fn glow_lichen_state_can_be_replaced(target_state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(target_state));
    bonemeal_is_air(target_state)
        || name == "glow_lichen"
        || (name == "water" && bonemeal_water_source(target_state))
}

/// `DefaultSpreaderConfig.canSpreadInto(level, pos, spreadPos)`.
fn glow_lichen_can_spread_into(
    world: &World,
    target_pos: Pos,
    face: &str,
) -> bool {
    let target_state = bonemeal_state_at(world, target_pos);
    glow_lichen_state_can_be_replaced(target_state)
        && glow_lichen_is_valid_state_for_placement(world, target_state, target_pos, face)
}

/// `MultifaceBlock.getStateForPlacement(existingState, level, pos, face)`.
fn glow_lichen_state_for_placement(
    world: &World,
    existing_state: u16,
    target_pos: Pos,
    face: &str,
) -> Option<u16> {
    if !glow_lichen_is_valid_state_for_placement(world, existing_state, target_pos, face) {
        return None;
    }
    let is_glow = crate::minecraft_data::block_name(block_of_state(existing_state)) == "glow_lichen";
    let base = if is_glow {
        existing_state
    } else {
        let block = crate::minecraft_data::id_by_name("glow_lichen")?;
        let waterlogged = if bonemeal_water_source(existing_state) {
            "true"
        } else {
            "false"
        };
        crate::world::block::state_with(block, &[("waterlogged", waterlogged)])?
    };
    crate::world::block::state_with_over(base, &[(face, "true")])
}

/// Positions des trois `SpreadType` (`SAME_POSITION`, `SAME_PLANE`,
/// `WRAP_AROUND`) pour `(face, toward)`.
fn spread_positions(pos: Pos, face: &str, toward: &str) -> [Pos; 3] {
    let f = BONEMEAL_DIRECTIONS
        .iter()
        .find(|(name, _)| *name == face)
        .map(|(_, d)| *d)
        .unwrap_or((0, 1, 0));
    let t = BONEMEAL_DIRECTIONS
        .iter()
        .find(|(name, _)| *name == toward)
        .map(|(_, d)| *d)
        .unwrap_or((0, 1, 0));
    [
        pos,
        (pos.0 + t.0, pos.1 + t.1, pos.2 + t.2),
        (
            pos.0 + t.0 + f.0,
            pos.1 + t.1 + f.1,
            pos.2 + t.2 + f.2,
        ),
    ]
}

fn spread_pos_face(face: &str, toward: &str, kind: usize) -> &'static str {
    match kind {
        0 => {
            // SAME_POSITION : nouvelle face = toward.
            BONEMEAL_DIRECTIONS
                .iter()
                .find(|(name, _)| *name == toward)
                .map(|(name, _)| *name)
                .unwrap_or("north")
        }
        1 => BONEMEAL_DIRECTIONS
            .iter()
            .find(|(name, _)| *name == face)
            .map(|(name, _)| *name)
            .unwrap_or("north"),
        _ => direction_opposite(toward),
    }
}

/// `MultifaceSpreader.getSpreadFromFaceTowardDirection(...)` avec le prédicat
/// `canSpreadInto`. Renvoie `(position, face)` de la propagation.
fn glow_lichen_spread_from_face_toward_direction(
    world: &World,
    state: u16,
    pos: Pos,
    face: &str,
    toward: &str,
) -> Option<(Pos, &'static str)> {
    let face_axis = |dir: &str| match dir {
        "north" | "south" => 0u8,
        "west" | "east" => 1,
        _ => 2,
    };
    if face_axis(toward) == face_axis(face) {
        return None;
    }
    if !(multiface_has_face(state, face) && !multiface_has_face(state, toward)) {
        return None;
    }
    let positions = spread_positions(pos, face, toward);
    for (kind, target) in positions.iter().enumerate() {
        let spread_face = spread_pos_face(face, toward, kind);
        if glow_lichen_can_spread_into(world, *target, spread_face) {
            return Some((*target, spread_face));
        }
    }
    None
}

/// `Util.shuffledCopy` : Fisher-Yates avec `nextInt(i + 1)`, de la fin vers le
/// début (comme `Explosion`/`Util.shuffle`).
fn shuffled_directions(rng: &mut u32) -> [&'static str; 6] {
    let mut dirs = ["down", "up", "north", "south", "west", "east"];
    for i in (1..dirs.len()).rev() {
        let j = rand_int(rng, (i + 1) as u32) as usize;
        dirs.swap(i, j);
    }
    dirs
}

/// `MultifaceSpreader.spreadFromFaceTowardRandomDirection`.
fn glow_lichen_spread_from_face_toward_random_direction(
    world: &World,
    state: u16,
    pos: Pos,
    face: &str,
    rng: &mut u32,
) -> Option<(Pos, &'static str)> {
    for toward in shuffled_directions(rng) {
        if let Some(spread) =
            glow_lichen_spread_from_face_toward_direction(world, state, pos, face, toward)
        {
            return Some(spread);
        }
    }
    None
}

/// `MultifaceSpreader.spreadFromRandomFaceTowardRandomDirection` : faces
/// mélangées (`Direction.allShuffled`) filtrées par `canSpreadFrom` (= a une
/// face), puis tentative sur chaque face jusqu'au premier succès.
fn glow_lichen_spread_random(
    world: &World,
    state: u16,
    pos: Pos,
    rng: &mut u32,
) -> Option<(Pos, &'static str)> {
    for face in shuffled_directions(rng) {
        if !multiface_has_face(state, face) {
            continue;
        }
        if let Some(spread) =
            glow_lichen_spread_from_face_toward_random_direction(world, state, pos, face, rng)
        {
            return Some(spread);
        }
    }
    None
}

/// `GlowLichenBlock.isValidBonemealTarget` : existe une face portée et une
/// direction perpendiculaire avec une propagation possible
/// (`canSpreadInAnyDirection` sur les 6 directions).
fn glow_lichen_can_spread_in_any_direction(
    world: &World,
    state: u16,
    pos: Pos,
) -> bool {
    for (face, _) in BONEMEAL_DIRECTIONS {
        if !multiface_has_face(state, face) {
            continue;
        }
        for (toward, _) in BONEMEAL_DIRECTIONS {
            if glow_lichen_spread_from_face_toward_direction(
                world, state, pos, face, toward,
            )
            .is_some()
            {
                return true;
            }
        }
    }
    false
}

/// `GlowLichenBlock.performBonemeal` : `spreader.spreadFromRandomFaceTowardRandomDirection`.
fn glow_lichen_bonemeal(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let Some((spread_pos, face)) = glow_lichen_spread_random(world, state, pos, rng) else {
        return;
    };
    let existing = bonemeal_state_at(world, spread_pos);
    if let Some(next) = glow_lichen_state_for_placement(world, existing, spread_pos, face) {
        bonemeal_set_state(world, spread_pos, next, dirty);
    }
}

fn bonemealable_is_valid(world: &World, pos: Pos, state: u16) -> bool {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if let Some(max_age) = crate::world::block::crops::crop_max_age(name) {
        return bonemeal_age(state).map_or(false, |age| age < max_age);
    }
    match name {
        "sweet_berry_bush" => bonemeal_age(state).map_or(false, |age| age < 3),
        "cocoa" => bonemeal_age(state).map_or(false, |age| age < 2),
        "seagrass" | "sea_pickle" | "grass" | "fern" | "sunflower"
        | "lilac" | "rose_bush" | "peony" | "pink_petals"
        | "small_dripleaf" => true,
        "azalea" | "flowering_azalea" => {
            let above = bonemeal_state_at(world, (pos.0, pos.1 + 1, pos.2));
            fluid_of_state_or_waterlogged(above).is_none()
        }
        "moss_block" | "grass_block" | "crimson_nylium" | "warped_nylium" => {
            let above = bonemeal_state_at(world, (pos.0, pos.1 + 1, pos.2));
            bonemeal_is_air(above)
        }
        "big_dripleaf_stem" => plant_head_pos(
            world,
            pos,
            "big_dripleaf_stem",
            (0, 1, 0),
            "big_dripleaf",
        )
        .is_some_and(|head| {
            big_dripleaf_can_place_at(world, (head.0, head.1 + 1, head.2))
        }),
        "brown_mushroom" | "red_mushroom" => true,
        "crimson_fungus" => {
            let below = bonemeal_state_at(world, (pos.0, pos.1 - 1, pos.2));
            crate::minecraft_data::block_name(block_of_state(below)) == "crimson_nylium"
        }
        "warped_fungus" => {
            let below = bonemeal_state_at(world, (pos.0, pos.1 - 1, pos.2));
            crate::minecraft_data::block_name(block_of_state(below)) == "warped_nylium"
        }
        "glow_lichen" => glow_lichen_can_spread_in_any_direction(world, state, pos),
        "big_dripleaf" => {
            let above = bonemeal_state_at(world, (pos.0, pos.1 + 1, pos.2));
            big_dripleaf_can_replace(above)
        }
        "pitcher_crop" => {
            let Some((lower_pos, lower_state)) = pitcher_lower_half(world, pos, state) else {
                return false;
            };
            let next_age = bonemeal_age(lower_state).unwrap_or(0) as i32 + 1;
            pitcher_can_grow(world, lower_pos, lower_state, next_age)
        }
        "kelp" => {
            let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
            is_water_block(above)
        }
        "kelp_plant" => {
            let dir = (0, 1, 0);
            plant_head_pos(world, pos, "kelp_plant", dir, "kelp").is_some_and(|head| {
                let above = world.get_state_world(head.0, head.1 + 1, head.2);
                is_water_block(above)
            })
        }
        "twisting_vines" => {
            let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
            is_air_state(above)
        }
        "twisting_vines_plant" => {
            let dir = (0, 1, 0);
            plant_head_pos(world, pos, "twisting_vines_plant", dir, "twisting_vines")
                .is_some_and(|head| {
                    let above = world.get_state_world(head.0, head.1 + 1, head.2);
                    is_air_state(above)
                })
        }
        "weeping_vines" => {
            let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
            is_air_state(below)
        }
        "weeping_vines_plant" => {
            let dir = (0, -1, 0);
            plant_head_pos(world, pos, "weeping_vines_plant", dir, "weeping_vines")
                .is_some_and(|head| {
                    let below = world.get_state_world(head.0, head.1 - 1, head.2);
                    is_air_state(below)
                })
        }
        "cave_vines" | "cave_vines_plant" => property(state, "berries") != Some("true"),
        "rooted_dirt" => is_air_state(world.get_state_world(pos.0, pos.1 - 1, pos.2)),
        "mangrove_leaves" => is_air_state(world.get_state_world(pos.0, pos.1 - 1, pos.2)),
        "bamboo_sapling" => is_air_state(world.get_state_world(pos.0, pos.1 + 1, pos.2)),
        "bamboo" => {
            let above = bamboo_height_above(world, pos);
            let below = bamboo_height_below(world, pos);
            if above + below + 1 >= 16 {
                return false;
            }
            let check = world.get_state_world(pos.0, pos.1 + above, pos.2);
            property(check, "stage") != Some("1")
        }
        _ => false,
    }
}

/// `BonemealableBlock.isBonemealSuccess` : probabilités Vanilla pour les
/// blocs à feature (`azalea` 45 %, champignons/fungus 40 %), toujours vrai
/// pour les autres (les pousses ont leur tirage dans `sapling::try_bonemeal`).
fn bonemealable_is_success(_world: &World, state: u16, rng: &mut u32) -> bool {
    match crate::minecraft_data::block_name(block_of_state(state)) {
        "azalea" | "flowering_azalea" => rand01(rng) < 0.45,
        "brown_mushroom" | "red_mushroom" | "crimson_fungus" | "warped_fungus" => {
            rand01(rng) < 0.4
        }
        _ => true,
    }
}

fn bamboo_height_above(world: &World, pos: Pos) -> i32 {
    let mut i = 0;
    while i < 16 {
        let p = (pos.0, pos.1 + i + 1, pos.2);
        if crate::minecraft_data::block_name(block_of_state(world.get_state_world(p.0, p.1, p.2)))
            != "bamboo"
        {
            break;
        }
        i += 1;
    }
    i
}

fn bamboo_height_below(world: &World, pos: Pos) -> i32 {
    let mut i = 0;
    while i < 16 {
        let p = (pos.0, pos.1 - i - 1, pos.2);
        if crate::minecraft_data::block_name(block_of_state(world.get_state_world(p.0, p.1, p.2)))
            != "bamboo"
        {
            break;
        }
        i += 1;
    }
    i
}

/// `BambooStalkBlock.growBamboo(state, level, pos, random, height)` : pose un
/// nouveau bambou à `pos.above()` avec `age`/`leaves`/`stage` Vanilla.
fn grow_bamboo(
    world: &mut World,
    state: u16,
    pos: Pos,
    rng: &mut u32,
    height: i32,
    dirty: &mut Vec<ChunkKey>,
) {
    let below_pos = (pos.0, pos.1 - 1, pos.2);
    let below2_pos = (pos.0, pos.1 - 2, pos.2);
    let below_state = world.get_state_world(below_pos.0, below_pos.1, below_pos.2);
    let below2_state = world.get_state_world(below2_pos.0, below2_pos.1, below2_pos.2);
    let below_is_bamboo =
        crate::minecraft_data::block_name(block_of_state(below_state)) == "bamboo";
    let below2_is_bamboo =
        crate::minecraft_data::block_name(block_of_state(below2_state)) == "bamboo";
    let mut leaves = "none";
    if height >= 1 {
        if below_is_bamboo && property(below_state, "leaves") != Some("none") {
            leaves = "large";
            if below2_is_bamboo {
                if let Some(next_below) =
                    crate::world::block::state_with_over(below_state, &[("leaves", "small")])
                {
                    bonemeal_set_state(world, below_pos, next_below, dirty);
                }
                if let Some(next_below2) =
                    crate::world::block::state_with_over(below2_state, &[("leaves", "none")])
                {
                    bonemeal_set_state(world, below2_pos, next_below2, dirty);
                }
            }
        } else {
            leaves = "small";
        }
    }
    let age = if property(state, "age") == Some("1") || below2_is_bamboo {
        "1"
    } else {
        "0"
    };
    let stage = if (height >= 11 && rand01(rng) < 0.25) || height == 15 {
        "1"
    } else {
        "0"
    };
    let Some(bamboo_id) = crate::minecraft_data::id_by_name("bamboo") else {
        return;
    };
    let Some(next) = crate::world::block::state_with(
        bamboo_id,
        &[("age", age), ("leaves", leaves), ("stage", stage)],
    ) else {
        return;
    };
    let target = (pos.0, pos.1 + 1, pos.2);
    bonemeal_set_state(world, target, next, dirty);
}

fn bonemealable_perform(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if let Some(max_age) = crate::world::block::crops::crop_max_age(name) {
        let Some(age) = bonemeal_age(state) else {
            return;
        };
        if age >= max_age {
            return;
        }
        // `CropBlock.performBonemeal` / `StemBlock.performBonemeal` :
        // `Mth.nextInt(random, 2, 5)` = 2..=5 (inclusif) ; la fleur de
        // torche (`TorchflowerCropBlock.getBonemealAgeIncrease`) avance de 1
        // sans tirage et devient le bloc `torchflower` à l'âge 2.
        let is_torchflower = name == "torchflower_crop";
        let next_age = if is_torchflower {
            (age + 1).min(max_age)
        } else {
            (age + 2 + rand_int(rng, 4)).min(max_age)
        };
        let next = if is_torchflower && next_age >= 2 {
            crate::minecraft_data::id_by_name("torchflower").map(default_state)
        } else {
            let age_text = next_age.to_string();
            crate::world::block::state_with_over(state, &[("age", age_text.as_str())])
        };
        if let Some(next) = next {
            bonemeal_set_state(world, pos, next, dirty);
            // `StemBlock.performBonemeal` : à l'âge 7, appelle aussitôt
            // `state.randomTick(level, pos, random)` (tentative de fruit).
            if matches!(name, "pumpkin_stem" | "melon_stem") && next_age == 7 {
                let more = crate::world::block::crops::random_tick_stem(world, pos, rng);
                for key in more {
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                }
            }
        }
        return;
    }
    match name {
        "sweet_berry_bush" => {
            if let Some(age) = bonemeal_age(state) {
                let next_age = (age + 1).min(3).to_string();
                if let Some(next) =
                    crate::world::block::state_with_over(state, &[("age", next_age.as_str())])
                {
                    bonemeal_set_state(world, pos, next, dirty);
                }
            }
        }
        "cocoa" => {
            if let Some(age) = bonemeal_age(state) {
                if age < 2 {
                    let next_age = (age + 1).to_string();
                    if let Some(next) = crate::world::block::state_with_over(
                        state,
                        &[("age", next_age.as_str())],
                    ) {
                        bonemeal_set_state(world, pos, next, dirty);
                    }
                }
            }
        }
        "seagrass" => seagrass_bonemeal(world, pos, dirty),
        "sea_pickle" => {
            // `SeaPickleBlock.performBonemeal` : uniquement vivant
            // (`waterlogged=true`) et sur `#coral_blocks`.
            if property(state, "waterlogged") != Some("true") {
                return;
            }
            let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
            if !is_coral_block_name(crate::minecraft_data::block_name(block_of_state(below))) {
                return;
            }
            let Some(pickle_id) = crate::minecraft_data::id_by_name("sea_pickle") else {
                return;
            };
            let mut j = 1i32;
            let mut l = 0i32;
            let mut j1 = 0i32;
            let i1 = pos.0 - 2;
            for k1 in 0..5 {
                for l1 in 0..j {
                    let i2 = 2 + pos.1 - 1;
                    for j2 in (i2 - 2)..i2 {
                        let p = (i1 + k1, j2, pos.2 - j1 + l1);
                        if p == pos || rand_int(rng, 6) != 0 {
                            continue;
                        }
                        let s = world.get_state_world(p.0, p.1, p.2);
                        if !is_water_block(s) {
                            continue;
                        }
                        let below_p = world.get_state_world(p.0, p.1 - 1, p.2);
                        if is_coral_block_name(crate::minecraft_data::block_name(
                            block_of_state(below_p),
                        )) {
                            let pickles = (rand_int(rng, 4) + 1).to_string();
                            if let Some(next) = crate::world::block::state_with(
                                pickle_id,
                                &[("pickles", pickles.as_str())],
                            ) {
                                bonemeal_set_state(world, p, next, dirty);
                            }
                        }
                    }
                }
                if l < 2 {
                    j += 2;
                    j1 += 1;
                } else {
                    j -= 2;
                    j1 -= 1;
                }
                l += 1;
            }
            if let Some(next) =
                crate::world::block::state_with_over(state, &[("pickles", "4")])
            {
                bonemeal_set_state(world, pos, next, dirty);
            }
        }
        "kelp" => grow_plant_head(world, pos, state, "kelp_plant", (0, 1, 0), 1, dirty),
        "kelp_plant" => {
            if let Some(head) = plant_head_pos(world, pos, "kelp_plant", (0, 1, 0), "kelp") {
                let head_state = world.get_state_world(head.0, head.1, head.2);
                grow_plant_head(world, head, head_state, "kelp_plant", (0, 1, 0), 1, dirty);
            }
        }
        "twisting_vines" => {
            let n = nether_vines_growth(rng);
            grow_plant_head(
                world,
                pos,
                state,
                "twisting_vines_plant",
                (0, 1, 0),
                n,
                dirty,
            );
        }
        "twisting_vines_plant" => {
            if let Some(head) =
                plant_head_pos(world, pos, "twisting_vines_plant", (0, 1, 0), "twisting_vines")
            {
                let head_state = world.get_state_world(head.0, head.1, head.2);
                let n = nether_vines_growth(rng);
                grow_plant_head(
                    world,
                    head,
                    head_state,
                    "twisting_vines_plant",
                    (0, 1, 0),
                    n,
                    dirty,
                );
            }
        }
        "weeping_vines" => {
            let n = nether_vines_growth(rng);
            grow_plant_head(
                world,
                pos,
                state,
                "weeping_vines_plant",
                (0, -1, 0),
                n,
                dirty,
            );
        }
        "weeping_vines_plant" => {
            if let Some(head) =
                plant_head_pos(world, pos, "weeping_vines_plant", (0, -1, 0), "weeping_vines")
            {
                let head_state = world.get_state_world(head.0, head.1, head.2);
                let n = nether_vines_growth(rng);
                grow_plant_head(
                    world,
                    head,
                    head_state,
                    "weeping_vines_plant",
                    (0, -1, 0),
                    n,
                    dirty,
                );
            }
        }
        "cave_vines" | "cave_vines_plant" => {
            if let Some(next) =
                crate::world::block::state_with_over(state, &[("berries", "true")])
            {
                bonemeal_set_state(world, pos, next, dirty);
            }
        }
        "grass" | "fern" => {
            // `TallGrassBlock.performBonemeal` : `tall_grass` / `large_fern`
            // si le bas peut survivre (`#dirt`/`farmland`) et le haut est vide.
            let tall_name = if name == "fern" {
                "large_fern"
            } else {
                "tall_grass"
            };
            let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
            let below_block = block_of_state(below);
            let below_ok = crate::world::gen::tags::is_in_tag("minecraft:dirt", below_block)
                || crate::minecraft_data::block_name(below_block) == "farmland";
            let above = (pos.0, pos.1 + 1, pos.2);
            if !below_ok || !is_air_state(world.get_state_world(above.0, above.1, above.2)) {
                return;
            }
            let Some(tall_id) = crate::minecraft_data::id_by_name(tall_name) else {
                return;
            };
            let Some(lower) = crate::world::block::state_with(tall_id, &[("half", "lower")])
            else {
                return;
            };
            let Some(upper) = crate::world::block::state_with(tall_id, &[("half", "upper")])
            else {
                return;
            };
            bonemeal_set_state(world, pos, lower, dirty);
            bonemeal_set_state(world, above, upper, dirty);
        }
        "sunflower" | "lilac" | "rose_bush" | "peony" => {
            // `TallFlowerBlock.performBonemeal` : `popResource` d'un item de
            // la fleur à la position.
            spawn_pop_resource(pos, name, 1, rng);
        }
        "rooted_dirt" => {
            let below = (pos.0, pos.1 - 1, pos.2);
            if is_air_state(world.get_state_world(below.0, below.1, below.2)) {
                if let Some(block) = crate::minecraft_data::id_by_name("hanging_roots") {
                    let s = default_state(block);
                    bonemeal_set_state(world, below, s, dirty);
                }
            }
        }
        "mangrove_leaves" => {
            let below = (pos.0, pos.1 - 1, pos.2);
            if is_air_state(world.get_state_world(below.0, below.1, below.2)) {
                if let Some(block) = crate::minecraft_data::id_by_name("mangrove_propagule") {
                    if let Some(s) = crate::world::block::state_with(
                        block,
                        &[("hanging", "true"), ("age", "0")],
                    ) {
                        bonemeal_set_state(world, below, s, dirty);
                    }
                }
            }
        }
        "pink_petals" => {
            let amount = property(state, "flower_amount")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1);
            if amount < 4 {
                let next_amount = (amount + 1).to_string();
                if let Some(next) = crate::world::block::state_with_over(
                    state,
                    &[("flower_amount", next_amount.as_str())],
                ) {
                    bonemeal_set_state(world, pos, next, dirty);
                }
            } else {
                spawn_pop_resource(pos, "pink_petals", 1, rng);
            }
        }
        "bamboo_sapling" => {
            if let Some(block) = crate::minecraft_data::id_by_name("bamboo") {
                if let Some(s) = crate::world::block::state_with(block, &[("leaves", "small")]) {
                    let target = (pos.0, pos.1 + 1, pos.2);
                    bonemeal_set_state(world, target, s, dirty);
                }
            }
        }
        "bamboo" => {
            // `BambooStalkBlock.performBonemeal` : `1 + nextInt(2)` pousses,
            // chaque pousse vérifie hauteur totale < 16, `stage != 1` et case
            // au-dessus vide.
            let i = bamboo_height_above(world, pos);
            let j = bamboo_height_below(world, pos);
            let mut k = i + j + 1;
            let l = 1 + rand_int(rng, 2) as i32;
            let mut i_cur = i;
            for _ in 0..l {
                let blockpos = (pos.0, pos.1 + i_cur, pos.2);
                let blockstate = world.get_state_world(blockpos.0, blockpos.1, blockpos.2);
                let above = (blockpos.0, blockpos.1 + 1, blockpos.2);
                if k >= 16
                    || property(blockstate, "stage") == Some("1")
                    || !is_air_state(world.get_state_world(above.0, above.1, above.2))
                {
                    return;
                }
                grow_bamboo(world, blockstate, blockpos, rng, k, dirty);
                i_cur += 1;
                k += 1;
            }
        }
        "azalea" | "flowering_azalea" => {
            // `AzaleaBlock.performBonemeal` → `AzaleaTreeGrower` :
            // `AbstractTreeGrower.growTree` retire l'azalée, pose `azalea_tree`,
            // restaure l'état d'origine en cas d'échec.
            let _ = simple_bonemeal_feature(
                world,
                pos,
                state,
                "minecraft:azalea_tree",
                dirty,
            );
        }
        "brown_mushroom" | "red_mushroom" => {
            // `MushroomBlock.growMushroom` : retire le champignon puis pose la
            // feature géante (`HUGE_BROWN_MUSHROOM`/`HUGE_RED_MUSHROOM`),
            // restaure l'état en cas d'échec.
            let feature_name = if name == "brown_mushroom" {
                "minecraft:huge_brown_mushroom"
            } else {
                "minecraft:huge_red_mushroom"
            };
            let _ = simple_bonemeal_feature(world, pos, state, feature_name, dirty);
        }
        "crimson_fungus" | "warped_fungus" => {
            // `FungusBlock.performBonemeal` : pose `*_fungus_planted` à la
            // position (le champignon est écrasé par la feature, `planted=true`
            // comme dans `FungusBlock`), sans retrait préalable.
            let crimson = name == "crimson_fungus";
            if let Some(feature) = fungi_planted_feature(world, crimson) {
                let _ = place_bonemeal_feature(world, pos, &feature, dirty);
            }
        }
        "moss_block" => {
            // `MossBlock.performBonemeal` : `MOSS_PATCH_BONEMEAL` à
            // `pos.above()`.
            if let Some(feature) = moss_patch_bonemeal_feature(world) {
                let _ = place_bonemeal_feature(
                    world,
                    (pos.0, pos.1 + 1, pos.2),
                    &feature,
                    dirty,
                );
            }
        }
        "crimson_nylium" | "warped_nylium" => {
            // `NyliumBlock.performBonemeal` : à `pos.above()`, végétat° de
            // forêt cramoisie ou déformée + pousses du Nether + 1/8 lianes
            // torsadées (warped uniquement).
            let origin = (pos.0, pos.1 + 1, pos.2);
            let crimson = name == "crimson_nylium";
            if let Some(feature) = nylium_vegetation_bonemeal_feature(world, crimson) {
                let _ = place_bonemeal_feature(world, origin, &feature, dirty);
            }
            if !crimson {
                if let Some(feature) = nether_sprouts_bonemeal_feature() {
                    let _ = place_bonemeal_feature(world, origin, &feature, dirty);
                }
                if rand_int(rng, 8) == 0 {
                    let feature = twisting_vines_bonemeal_feature();
                    let _ = place_bonemeal_feature(world, origin, &feature, dirty);
                }
            }
        }
        "grass_block" => {
            // `GrassBlock.performBonemeal` : 128 tentatives au-dessus, marche
            // aléatoire dont chaque pas vérifie que le sol reste de l'herbe et
            // que la case n'est pas pleine ; si herbe courte (1/10) → pousse
            // haute ; si air : 1/8 feature de fleur du biome, sinon
            // `GRASS_BONEMEAL` (`single_piece_of_grass`).
            let origin = (pos.0, pos.1 + 1, pos.2);
            let grass_block_name = "grass_block";
            let grass_plant_id = crate::minecraft_data::id_by_name("grass");
            let grass_feature = grass_bonemeal_feature();
            for i in 0..128u32 {
                let mut blockpos = origin;
                let mut skip = false;
                for _ in 0..(i / 16) {
                    let dx = rand_int(rng, 3) as i32 - 1;
                    let dy = (rand_int(rng, 3) as i32 - 1)
                        * (rand_int(rng, 3) as i32)
                        / 2;
                    let dz = rand_int(rng, 3) as i32 - 1;
                    blockpos = (blockpos.0 + dx, blockpos.1 + dy, blockpos.2 + dz);
                    let below = bonemeal_state_at(
                        world,
                        (blockpos.0, blockpos.1 - 1, blockpos.2),
                    );
                    let cur = bonemeal_state_at(world, blockpos);
                    if crate::minecraft_data::block_name(block_of_state(below))
                        != grass_block_name
                        || bonemeal_collision_full(cur)
                    {
                        skip = true;
                        break;
                    }
                }
                if skip {
                    continue;
                }
                let cur = bonemeal_state_at(world, blockpos);
                if Some(block_of_state(cur)) == grass_plant_id && rand_int(rng, 10) == 0 {
                    // `TallGrassBlock.performBonemeal` sur l'herbe courte.
                    bonemealable_perform(world, blockpos, cur, rng, dirty);
                }
                if bonemeal_is_air(cur) {
                    if rand_int(rng, 8) == 0 {
                        if let Some(inline) = biome_flower_inline(world, blockpos) {
                            let _ = place_bonemeal_inline(world, blockpos, &inline, dirty);
                        }
                    } else if let Some(feature) = &grass_feature {
                        let _ = place_bonemeal_feature(world, blockpos, feature, dirty);
                    }
                }
            }
        }
        "glow_lichen" => {
            glow_lichen_bonemeal(world, pos, state, rng, dirty);
        }
        "small_dripleaf" => {
            if property(state, "half") == Some("upper") {
                let below = (pos.0, pos.1 - 1, pos.2);
                let below_state = bonemeal_state_at(world, below);
                bonemealable_perform(world, below, below_state, rng, dirty);
            } else {
                let above = (pos.0, pos.1 + 1, pos.2);
                let above_state = bonemeal_state_at(world, above);
                // `level.getFluidState(blockpos).createLegacyBlock()`.
                let legacy = if property(above_state, "waterlogged") == Some("true")
                    || fluid_of_state(above_state) == Some(FluidKind::Water)
                {
                    if property(above_state, "waterlogged") == Some("true") {
                        fluid_source_state(FluidKind::Water)
                    } else {
                        above_state
                    }
                } else {
                    crate::world::chunk::BLOCK_AIR
                };
                bonemeal_set_state(world, above, legacy, dirty);
                let facing = property(state, "facing").unwrap_or("north");
                big_dripleaf_place_with_random_height(world, pos, facing, rng, dirty);
            }
        }
        "big_dripleaf" => {
            let above = (pos.0, pos.1 + 1, pos.2);
            let above_state = bonemeal_state_at(world, above);
            if big_dripleaf_can_replace(above_state) {
                let facing = property(state, "facing").unwrap_or("north");
                big_dripleaf_place_stem(world, pos, facing, dirty);
                big_dripleaf_place_leaf(world, above, facing, dirty);
            }
        }
        "big_dripleaf_stem" => {
            if let Some(head) =
                plant_head_pos(world, pos, "big_dripleaf_stem", (0, 1, 0), "big_dripleaf")
            {
                let facing = property(state, "facing").unwrap_or("north");
                let above = (head.0, head.1 + 1, head.2);
                big_dripleaf_place_stem(world, head, facing, dirty);
                big_dripleaf_place_leaf(world, above, facing, dirty);
            }
        }
        "pitcher_crop" => {
            if let Some((lower_pos, lower_state)) = pitcher_lower_half(world, pos, state) {
                pitcher_grow(world, lower_pos, lower_state, dirty);
            }
        }
        _ => {}
    }
}

/// `BoneMealItem.growWaterPlant` (dispenser passe `direction = null`) : si la
/// cible est une source d'eau (`Blocks.WATER`, amount 8), 128 tentatives
/// placent une plante sous-marine sur une case d'eau source dans un rayon
/// croissant (`seagrass` par défaut) :
///   · dans un biome `#minecraft:produces_corals_from_bonemeal` (1.20.1 :
///     `minecraft:warm_ocean`), 1/4 des tentatives retirent un bloc de
///     `#minecraft:underwater_bonemeals` (`seagrass`, `#corals`,
///     `#wall_corals`) ; le mur de corail réessaie 4 orientations
///     horizontales (`NORTH, EAST, SOUTH, WEST`) jusqu'à `canSurvive` ;
///   · une algue existante a 1/10 chance de devenir haute ; si la cible est
///     déjà une algue (pas d'eau) la mutation `seagrass → tall_seagrass` a
///     lieu avec `nextInt(10) == 0` quand `canSurvive` est vrai.
///
/// `canSurvive` est évalué par type posé : `seagrass` (sol plein face UP hors
/// magma), coraux/algues/fans au sol (face UP du bloc dessous), wall fan
/// (face `facing` du bloc derrière).
fn grow_water_plant(
    world: &mut World,
    target: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    grow_water_plant_face(world, target, rng, dirty, None)
}

/// Variante de [`grow_water_plant`] avec la face cliquée du joueur
/// (`BoneMealItem.growWaterPlant(..., direction)` ; `None` pour le distributeur).
fn grow_water_plant_face(
    world: &mut World,
    target: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
    clicked_face: Option<(i32, i32, i32)>,
) -> bool {
    let state = world.get_state_world(target.0, target.1, target.2);
    if !is_water_block(state) || crate::world::fluid::state_amount(state) != 8 {
        return false;
    }
    let Some(seagrass_id) = crate::minecraft_data::id_by_name("seagrass") else {
        return false;
    };
    let seagrass_state = default_state(seagrass_id);
    for i in 0..128u32 {
        let mut blockpos = target;
        let mut skip = false;
        for _ in 0..(i / 16) {
            let dx = rand_int(rng, 3) as i32 - 1;
            let dy = (rand_int(rng, 3) as i32 - 1) * (rand_int(rng, 3) as i32) / 2;
            let dz = rand_int(rng, 3) as i32 - 1;
            blockpos = (blockpos.0 + dx, blockpos.1 + dy, blockpos.2 + dz);
            let s = bonemeal_state_at(world, blockpos);
            if bonemeal_collision_full(s) {
                skip = true;
                break;
            }
        }
        if skip {
            continue;
        }
        let mut placed_state = seagrass_state;
        if biome_produces_corals_from_bonemeal(world, blockpos) {
            let wall_dir = clicked_face
                .filter(|&(fx, _, fz)| fx != 0 || fz != 0);
            if i == 0 && wall_dir.is_some() {
                // `i == 0 && face.getAxis().isHorizontal()` : un mur de corail
                // orienté vers la face cliquée (`#minecraft:wall_corals`).
                let wall_corals = crate::world::gen::tags::tag_blocks("minecraft:wall_corals");
                if !wall_corals.is_empty() {
                    let pick =
                        wall_corals[rand_int(rng, wall_corals.len() as u32) as usize];
                    let facing = match wall_dir.unwrap() {
                        (0, _, -1) => "north",
                        (0, _, 1) => "south",
                        (-1, _, 0) => "west",
                        _ => "east",
                    };
                    placed_state = crate::world::block::state_with_over(
                        default_state(pick),
                        &[("facing", facing)],
                    )
                    .unwrap_or_else(|| default_state(pick));
                }
            } else if rand_int(rng, 4) == 0 {
                let candidates = underwater_bonemeals_states();
                if !candidates.is_empty() {
                    let pick = candidates[rand_int(rng, candidates.len() as u32) as usize];
                    placed_state = default_state(pick);
                }
            }
        }
        let placed_block = block_of_state(placed_state);
        if crate::world::gen::tags::is_in_tag("minecraft:wall_corals", placed_block)
            && property(placed_state, "facing").is_some()
        {
            let mut k = 0;
            while !underwater_plant_can_survive(world, blockpos, placed_state) && k < 4 {
                // `Direction.Plane.HORIZONTAL.getRandomDirection(random)` :
                // ordre Java NORTH, EAST, SOUTH, WEST.
                let facing = ["north", "east", "south", "west"]
                    [rand_int(rng, 4) as usize];
                if let Some(next) = crate::world::block::state_with_over(
                    placed_state,
                    &[("facing", facing)],
                ) {
                    placed_state = next;
                }
                k += 1;
            }
        }
        if underwater_plant_can_survive(world, blockpos, placed_state) {
            let cur = bonemeal_state_at(world, blockpos);
            if is_water_block(cur) && crate::world::fluid::state_amount(cur) == 8 {
                bonemeal_set_state(world, blockpos, placed_state, dirty);
            } else if crate::minecraft_data::block_name(block_of_state(cur)) == "seagrass"
                && rand_int(rng, 10) == 0
            {
                seagrass_bonemeal(world, blockpos, dirty);
            }
        }
    }
    true
}

/// Biomes de `minecraft:produces_corals_from_bonemeal`
/// (`worldgen/tags/worldgen/biome/produces_corals_from_bonemeal.json`, 1.20.1 :
/// `minecraft:warm_ocean`).
pub const CORAL_BONEMEAL_BIOMES: &[&str] = &["minecraft:warm_ocean"];

fn biome_produces_corals_from_bonemeal(world: &World, pos: Pos) -> bool {
    crate::world::block::environment::biome_at(world, pos)
        .map(|biome| CORAL_BONEMEAL_BIOMES.contains(&biome.key))
        .unwrap_or(false)
}

/// États par défaut de `#minecraft:underwater_bonemeals` dans l'ordre du tag
/// 1.20.1 : `seagrass`, `#corals` (`#coral_plants` + fans), `#wall_corals`.
fn underwater_bonemeals_states() -> Vec<u16> {
    let mut out = Vec::new();
    if let Some(seagrass) = crate::minecraft_data::id_by_name("seagrass") {
        out.push(seagrass);
    }
    out.extend(crate::world::gen::tags::tag_blocks("minecraft:corals"));
    out.extend(crate::world::gen::tags::tag_blocks("minecraft:wall_corals"));
    out
}

/// `canSurvive` des blocs posés par `BoneMealItem.growWaterPlant`.
fn underwater_plant_can_survive(world: &World, pos: Pos, state: u16) -> bool {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "seagrass" {
        let below = bonemeal_state_at(world, (pos.0, pos.1 - 1, pos.2));
        return bonemeal_face_sturdy(below, (0, 1, 0))
            && crate::minecraft_data::block_name(block_of_state(below)) != "magma_block";
    }
    if crate::world::gen::tags::is_in_tag("minecraft:wall_corals", block) {
        let facing = property(state, "facing").unwrap_or("north");
        let vec = match facing {
            "north" => (0, 0, -1),
            "south" => (0, 0, 1),
            "west" => (-1, 0, 0),
            _ => (1, 0, 0),
        };
        let support_pos = (pos.0 - vec.0, pos.1 - vec.1, pos.2 - vec.2);
        let support = bonemeal_state_at(world, support_pos);
        return bonemeal_face_sturdy(support, vec);
    }
    if crate::world::gen::tags::is_in_tag("minecraft:corals", block) {
        let below = bonemeal_state_at(world, (pos.0, pos.1 - 1, pos.2));
        return bonemeal_face_sturdy(below, (0, 1, 0));
    }
    false
}

/// Graine visuelle locale (le client Vanilla tire les particules de son
/// propre aléa : ne pas consommer `level.random` côté serveur).
fn visual_seed(pos: Pos, salt: u32) -> u32 {
    ((pos.0 as u32).wrapping_mul(73_856_093)
        ^ (pos.1 as u32).wrapping_mul(19_349_663)
        ^ (pos.2 as u32).wrapping_mul(83_492_791)
        ^ salt.wrapping_mul(0x9E37_79B9))
        | 1
}

fn local_gaussian(rng: &mut u32) -> f64 {
    let u1 = (rand01(rng) as f64).max(1e-7);
    let u2 = rand01(rng) as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// `BoneMealItem.addGrowthParticles(level, pos, count)` (levelEvent 1505,
/// `count == 0` → 15) : particules `HAPPY_VILLAGER` au centre puis `count`
/// (×3 pour l'eau et les blocs pleins) réparties dans la boîte du bloc, avec
/// filtre « le bloc sous la particule n'est pas de l'air ». Aléa visuel local
/// (gaussienne Box-Muller au lieu de `MarsagliaPolarGaussian`).
fn add_growth_particles(world: &mut World, pos: Pos, mut count: i32) {
    if count == 0 {
        count = 15;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if is_air_state(state) {
        return;
    }
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let mut px = pos.0;
    let mut py = pos.1;
    let mut pz = pos.2;
    let d0: f64;
    let d1: f64;
    if name == "water" {
        count *= 3;
        d1 = 1.0;
        d0 = 3.0;
    } else if crate::registry::is_full_cube(block) {
        py += 1;
        count *= 3;
        d0 = 3.0;
        d1 = 1.0;
    } else {
        d0 = 0.5;
        // `state.getShape(level, pos).max(Axis.Y)` : approximation par la
        // boîte de collision de l'état (1.0 si aucune).
        let max_y = crate::minecraft_data::block_by_id(block)
            .and_then(|b| b.state_boxes(state))
            .map(|boxes| boxes.iter().map(|b| b[4]).fold(0.0f32, f32::max))
            .unwrap_or(0.0);
        d1 = if max_y > 0.0 { max_y as f64 } else { 1.0 };
    }
    queue_particle(
        world,
        DispenserParticle {
            kind: DispenserParticleKind::HappyVillager,
            position: [px as f32 + 0.5, py as f32 + 0.5, pz as f32 + 0.5],
            velocity: [0.0, 0.0, 0.0],
        },
    );
    let mut vrng = visual_seed((px, py, pz), count as u32);
    for _ in 0..count {
        let d2 = local_gaussian(&mut vrng) * 0.02;
        let d3 = local_gaussian(&mut vrng) * 0.02;
        let d4 = local_gaussian(&mut vrng) * 0.02;
        let d5 = 0.5 - d0;
        let d6 = px as f64 + d5 + (rand01(&mut vrng) as f64) * d0 * 2.0;
        let d7 = py as f64 + (rand01(&mut vrng) as f64) * d1;
        let d8 = pz as f64 + d5 + (rand01(&mut vrng) as f64) * d0 * 2.0;
        let below = world.get_state_world(
            d6.floor() as i32,
            d7.floor() as i32 - 1,
            d8.floor() as i32,
        );
        if !is_air_state(below) {
            queue_particle(
                world,
                DispenserParticle {
                    kind: DispenserParticleKind::HappyVillager,
                    position: [d6 as f32, d7 as f32, d8 as f32],
                    velocity: [d2 as f32, d3 as f32, d4 as f32],
                },
            );
        }
    }
}

// ─────────────────── Insertion (goutteur → conteneur devant) ─────────────────

/// `HopperBlockEntity.addItem` : insère **un** item dans le conteneur devant
/// (aucune restriction de face, le distributeur n'est pas un
/// `WorldlyContainer`). Un conteneur jamais ouvert reçoit son état par défaut.
fn insert_one_into(world: &mut World, front: Pos, stack: ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    let block = world.get_block_world(front.0, front.1, front.2);
    // `HopperBlockEntity.getContainerAt` : le bloc doit être un conteneur
    // Vanilla (un état de registre orphelin — bloc cassé non élagué — ne
    // compte pas).
    if default_container(block).is_none() {
        return false;
    }
    let key = container_key(world, front, block);

    if let Some(inserted) = super::with_entity_mut(key, |be| insert_one(be, stack)) {
        return inserted;
    }
    // Aucun état enregistré : conteneur posé (ou de structure) jamais ouvert.
    let Some(mut be) = default_container(block) else {
        return false;
    };
    let inserted = insert_one(&mut be, stack);
    if inserted {
        super::store(key, be);
    }
    inserted
}

/// Clé de l'état d'un conteneur : la position elle-même, ou la clé canonique
/// d'un double coffre adjacent sur l'axe X (l'état du couple y vit).
fn container_key(world: &World, pos: Pos, block: u16) -> Pos {
    if !super::chest::is_chest_block(block) {
        return pos;
    }
    for dx in [-1i32, 1] {
        let n = (pos.0 + dx, pos.1, pos.2);
        if super::chest::is_chest_block(world.get_block_world(n.0, n.1, n.2)) {
            return super::chest::canonical_pos(pos, Some(n));
        }
    }
    pos
}

/// État par défaut d'un conteneur Vanilla (aucun état enregistré).
fn default_container(block: u16) -> Option<BlockEntity> {
    if super::chest::is_chest_block(block) {
        Some(BlockEntity::Chest(super::ChestState::single()))
    } else if super::barrel::is_barrel_block(block) {
        Some(BlockEntity::Barrel(super::BarrelState::single()))
    } else if super::hopper::is_hopper_block(block) {
        Some(BlockEntity::Hopper(super::HopperState::default()))
    } else if let Some(kind) = crate::container::furnace::block_kind(block) {
        Some(BlockEntity::Furnace(
            crate::container::furnace::FurnaceState::new(kind),
        ))
    } else if is_dispenser_block(block) {
        Some(BlockEntity::Dispenser(DispenserState::new(false)))
    } else if is_dropper_block(block) {
        Some(BlockEntity::Dispenser(DispenserState::new(true)))
    } else if super::chiseled_bookshelf::is_block(block) {
        // `ChiseledBookShelfBlockEntity` est un `Container` 6 slots.
        Some(BlockEntity::ChiseledBookShelf(
            super::ChiseledBookShelfState::new(),
        ))
    } else if super::shulker_box::is_shulker_box_block(block) {
        // `ShulkerBoxBlockEntity` est un `Container`/`WorldlyContainer` 27
        // slots : un goutteur peut y insérer (hors boîte de shulker).
        Some(BlockEntity::ShulkerBox(super::ShulkerBoxState::new()))
    } else {
        None
    }
}

/// `tryMoveInItem` : empile sur une pile identique, sinon première case vide ;
/// faces d'un fourneau respectées (`FurnaceBlockEntity.canPlaceItem`).
fn insert_one(target: &mut BlockEntity, stack: ItemStack) -> bool {
    match target {
        BlockEntity::Chest(c) => {
            let n = c.slot_count();
            insert_into_slots(&mut c.slots[..n], stack)
        }
        BlockEntity::Barrel(b) => insert_into_slots(&mut b.slots, stack),
        BlockEntity::Hopper(h) => insert_into_slots(&mut h.slots, stack),
        BlockEntity::Dispenser(d) => insert_into_slots(&mut d.slots, stack),
        BlockEntity::Furnace(f) => {
            if insert_into_slots(&mut f.slots[..1], stack) {
                return true;
            }
            if crate::container::furnace::fuel_slot_accepts(stack) {
                return insert_into_slots(&mut f.slots[1..2], stack);
            }
            false
        }
        BlockEntity::Sign(_) | BlockEntity::Spawner(_) | BlockEntity::Campfire(_) => false,
        // Bibliothèque sculptée : livre du tag, slot vide, un par slot.
        BlockEntity::ChiseledBookShelf(s) => {
            super::chiseled_bookshelf::insert_from_hopper(s, stack).is_some()
        }
        // La balise n'expose aucun slot de conteneur (paiement côté menu).
        BlockEntity::Beacon(_) => false,
        // Le conduit n'a aucun slot.
        BlockEntity::Conduit(_) => false,
        // La bannière n'a aucun slot.
        BlockEntity::Banner(_) => false,
        // Le bloc de structure n'a aucun slot.
        BlockEntity::Structure(_) => false,
        // Capteur/hurleur sculk : aucun slot.
        BlockEntity::SculkSensor(_) | BlockEntity::SculkShrieker(_) | BlockEntity::SculkCatalyst(_) => false,
        // Le pot décoré 1.20.1 n'a aucun inventaire.
        BlockEntity::DecoratedPot(_) => false,
        // Le bureau de lecture n'expose pas son livre aux distributeurs.
        BlockEntity::Lectern(_) => false,
        // `ShulkerBoxBlockEntity.canPlaceItemThroughFace` : refuse les boîtes
        // de shulker, accepte le reste.
        BlockEntity::ShulkerBox(s) => {
            crate::world::block_entity::shulker_box::can_fit_inside_container(stack)
                && insert_into_slots(&mut s.slots, stack)
        }
        // Bloc suspect : aucune exposition `Container`, l'item reste interne.
        BlockEntity::Brushable(_) => false,
        // Crâne/tête : aucune exposition `Container`.
        BlockEntity::Skull(_) => false,
        // Juke-box : `ContainerSingleItem`, pas un conteneur 9 slots pour le
        // distributeur (`DispenserBlock` ne le cible pas).
        BlockEntity::Jukebox(_) => false,
        // Cloche : aucune exposition `Container`.
        BlockEntity::Bell(_) => false,
        // Table d'enchantement : aucune exposition `Container`.
        BlockEntity::EnchantingTable(_) => false,
        // Bloc jigsaw : aucune exposition `Container`.
        BlockEntity::Jigsaw(_) => false,
        // Lit, comparateur, détecteur de lumière, portail de l'End : aucun
        // conteneur en 1.20.1.
        BlockEntity::Bed(_)
        | BlockEntity::Comparator(_)
        | BlockEntity::DaylightDetector(_)
        | BlockEntity::EndPortal(_) => false,
    }
}

/// `tryMoveInItem` : empile sur une pile identique, sinon première case vide.
fn insert_into_slots(slots: &mut [ItemStack], stack: ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    for s in slots.iter_mut() {
        if s.is_empty() {
            *s = ItemStack { count: 1, ..stack };
            return true;
        }
        if s.same_kind(stack) && s.count < crate::inventory::MAX_STACK {
            s.count += 1;
            return true;
        }
    }
    false
}

/// `BeehiveBlock.releaseBeesAndResetHoneyLevel` (sans entité) : remet
/// `honey_level` à 0 dans l'état du bloc et le registre, libère les abeilles
/// (poussées dans `World::pending_dispenser_mobs` pour l'app).
fn reset_hive_after_harvest(
    world: &mut World,
    hive: Pos,
    state: u16,
    dirty: &mut Vec<ChunkKey>,
) {
    if let Some(next) =
        crate::world::block::state_with_over(state, &[("honey_level", "0")])
    {
        world.set_state_world(hive.0, hive.1, hive.2, next);
    }
    dirty.push(chunk_key_of(hive));
    let hive_pos = crate::world::gen::feature::Pos::new(hive.0, hive.1, hive.2);
    crate::world::block_entity::beehive::set_honey_level(hive_pos, 0);
    for mob in crate::world::block_entity::beehive::release_all(hive_pos) {
        world.pending_dispenser_mobs.push((hive, mob));
    }
}

/// `DefaultDispenseItemBehavior` de la bouteille de verre : consomme un verre
/// et rend le liquide dans le slot (pile vide) ou l'ajoute au conteneur /
/// l'éjecte. `gameEvent(FLUID_PICKUP)` au distributeur si la pile est vidée.
fn take_liquid(
    world: &mut World,
    pos: Pos,
    facing: Dir,
    container: &mut DispenserState,
    stack: ItemStack,
    liquid: ItemStack,
    rng: &mut u32,
) -> ItemStack {
    let remaining = consume_one(stack);
    if remaining.is_empty() {
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::FluidPickup,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            crate::world::game_event::GameEventContext::new(false, None),
        );
        liquid
    } else {
        if container.add_item(liquid).is_none() {
            overflow_dispense(world, pos, facing, liquid, rng);
        }
        remaining
    }
}

/// État ciré (`HoneycombItem.getWaxed`) : `waxed_<nom>` aux mêmes
/// propriétés, `None` si le bloc n'a pas de variante cirée.
fn waxed_state(state: u16) -> Option<u16> {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name.starts_with("waxed_") || name == "unknown" {
        return None;
    }
    let waxed_name = format!("waxed_{name}");
    let waxed_block = crate::minecraft_data::id_by_name(&waxed_name)?;
    let props = crate::world::block::state_properties(state);
    let pairs: Vec<(&str, &str)> = props
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    crate::world::block::state_with(waxed_block, &pairs)
}

/// Feu de camp ou bougie éteinte (`CampfireBlock.canLight`,
/// `CandleBlock.canLight`, `CandleCakeBlock.canLight`) : état `lit=true`.
fn lightable_state(state: u16, name: &str) -> Option<u16> {
    let is_candle = name == "candle"
        || name == "candle_cake"
        || name.ends_with("_candle")
        || name.ends_with("_candle_cake");
    if !(matches!(name, "campfire" | "soul_campfire") || is_candle) {
        return None;
    }
    if crate::world::block::property(state, "lit") != Some("false") {
        return None;
    }
    crate::world::block::state_with_over(state, &[("lit", "true")])
}

/// Pile d'item pur (`item_id_u16`) sans méta.
fn named_item_stack(name: &str) -> ItemStack {
    match crate::minecraft_data::item_id_u16(name) {
        Some(id) => ItemStack::new_item(id, 1),
        None => ItemStack::EMPTY,
    }
}

/// `hurtAndBreak(1)` sur une pile de distributeur : +1 de dégâts, pile vide
/// si la durabilité maximale est atteinte.
fn damage_one(mut stack: ItemStack) -> ItemStack {
    if !stack.is_damageable() {
        return stack;
    }
    stack.damage = stack.damage.saturating_add(1);
    if stack.damage >= stack.max_damage() {
        ItemStack::EMPTY
    } else {
        stack
    }
}

/// `Block.popResource` : lâche `count` exemplaires d'un item au centre du bloc
/// `pos` (entité mise en file pour l'app).
fn spawn_pop_resource(pos: Pos, item_name: &str, count: u32, rng: &mut u32) {
    let Some(item_id) = crate::minecraft_data::item_id_u16(item_name) else {
        return;
    };
    let block_id = crate::container::furnace::visual_block(item_name);
    let ent = ItemEntity::spawn_item(item_id, block_id, count, pos.0, pos.1, pos.2, rng);
    DISPENSED_ITEMS.with(|slot| slot.borrow_mut().push(ent));
}

/// `PotionUtils.setPotion(..., Potions.WATER)` : toutes les potions d'eau du
/// distributeur reçoivent la méta `potion = water`.
fn ensure_water_potion_meta(pos: Pos, container: &DispenserState) {
    let potion_id = crate::minecraft_data::item_id_u16("potion").unwrap_or(0);
    let mut metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
    let mut changed = false;
    for (i, slot) in container.slots.iter().enumerate() {
        if slot.is_empty() || !slot.item || slot.id != potion_id {
            continue;
        }
        let needs_water = metas
            .get(i)
            .and_then(|m| m.as_ref())
            .and_then(|m| m.potion.as_deref())
            != Some("water");
        if needs_water {
            if metas.len() <= i {
                metas.resize(i + 1, None);
            }
            let mut meta = metas[i].clone().unwrap_or_default();
            meta.potion = Some("water".to_string());
            metas[i] = Some(meta);
            changed = true;
        }
    }
    if changed {
        crate::container::store_block_entity_meta(pos, metas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde à un chunk vide (pas de worldgen : tests rapides et déterministes).
    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Monde à région 3×3 de chunks vides (les features de la poudre d'os
    /// exigent la région 3×3 chargée, comme la décoration).
    fn empty_world_3x3(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        for dz in -1..=1 {
            for dx in -1..=1 {
                world
                    .chunks
                    .insert((dx, dz), Arc::new(Mutex::new(Chunk::new(dx, dz))));
            }
        }
        world
    }

    fn state_of(name: &str) -> u16 {
        crate::world::block::default_state(
            crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc {name} absent")),
        )
    }

    fn count_blocks(world: &World, names: &[&str], x0: i32, x1: i32, y0: i32, y1: i32, z0: i32, z1: i32) -> usize {
        let mut count = 0;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let n = crate::minecraft_data::block_name(block_of_state(
                        world.get_state_world(x, y, z),
                    ));
                    if names.contains(&n) {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Pose un distributeur orienté `facing` et son état (9 slots).
    fn place_dispenser(
        world: &mut World,
        pos: Pos,
        facing: &str,
        dropper: bool,
        state: DispenserState,
    ) {
        let name = if dropper { "dropper" } else { "dispenser" };
        let block = crate::minecraft_data::id_by_name(name).expect(name);
        let state_id =
            crate::world::block::state_with(block, &[("facing", facing), ("triggered", "false")])
                .expect("état de distributeur");
        world.set_state_world(pos.0, pos.1, pos.2, state_id);
        super::super::store(pos, BlockEntity::Dispenser(state));
    }

    fn arrow_stack(count: u8) -> ItemStack {
        ItemStack::new_item(crate::minecraft_data::item_id_u16("arrow").unwrap(), count)
    }

    /// Flèche : tirée dans la direction `facing` (+X pour `east`), le slot est
    /// consommé. Registre de projectiles : nettoyé par le test.
    #[test]
    fn dispenser_shoots_arrow_toward_facing() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        let mut world = empty_world(1);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        be.slots[4] = arrow_stack(3);
        place_dispenser(&mut world, pos, "east", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let arrows = projectile::take_projectiles();
        assert_eq!(arrows.len(), 1, "une flèche tirée");
        assert_eq!(arrows[0].kind, ProjectileKind::Arrow);
        assert!(
            arrows[0].velocity.x > 1.0 && arrows[0].velocity.x.abs() > arrows[0].velocity.z.abs(),
            "tir vers l'est (vélocité {:?})",
            arrows[0].velocity
        );
        assert!(
            arrows[0].position.x > pos.0 as f32 + 0.5,
            "position devant le bloc"
        );
        assert_eq!(
            super::super::kind_at(pos),
            Some(super::super::BlockEntityKind::Dispenser)
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[4].count, 2, "1 flèche consommée")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Œuf et boule de neige : lancés (registre `entity::projectile`).
    #[test]
    fn dispenser_throws_egg_and_snowball() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        let mut world = empty_world(2);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(crate::minecraft_data::item_id_u16("egg").unwrap(), 1);
        be.slots[1] =
            ItemStack::new_item(crate::minecraft_data::item_id_u16("snowball").unwrap(), 1);
        place_dispenser(&mut world, pos, "up", false, be);

        // `random_slot` peut tirer l'un ou l'autre : deux déclenchements
        // vident les deux slots.
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let kinds: Vec<ProjectileKind> = projectile::take_projectiles()
            .iter()
            .map(|p| p.kind)
            .collect();
        assert!(
            kinds.contains(&ProjectileKind::Egg),
            "œuf lancé ({kinds:?})"
        );
        assert!(
            kinds.contains(&ProjectileKind::Snowball),
            "boule de neige lancée"
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.is_empty(), "les deux slots sont consommés")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Seau d'eau : la source est posée devant, le slot devient un seau vide.
    #[test]
    fn dispenser_water_bucket_places_fluid() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(3);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("water_bucket").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            fluid_of_state(world.get_state_world(front.0, front.1, front.2)),
            Some(FluidKind::Water)
        );
        assert!(!dirty.is_empty(), "le chunk du fluide est renvoyé sale");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                let bucket = crate::minecraft_data::item_id_u16("bucket").unwrap();
                assert!(
                    d.slots[0].item && d.slots[0].id == bucket,
                    "seau vide rendu"
                );
                assert_eq!(d.slots[0].count, 1);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // Seau de lave : même comportement.
        let mut world = empty_world(4);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("lava_bucket").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "up", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            fluid_of_state(world.get_state_world(pos.0, pos.1 + 1, pos.2)),
            Some(FluidKind::Lava)
        );
        super::super::forget(pos);
    }

    /// Seau d'eau sur un bloc remplaçable non liquide : le bloc est remplacé
    /// par de l'eau, son butin est mis en file (`destroyBlock(pos, true)`) et
    /// la casse émet `levelEvent 2001` (`DispenserLevelEvent::BlockBreak`).
    #[test]
    fn dispenser_water_bucket_replaces_replaceable_block_with_drop() {
        data();
        let _guard = super::super::test_lock();
        clear_dispenser_level_events();
        let mut world = empty_world(5);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let grass = state_of("grass");
        world.set_state_world(front.0, front.1 - 1, front.2, state_of("dirt"));
        world.set_state_world(front.0, front.1, front.2, grass);
        world.pending_piston_drops.clear();
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("water_bucket").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            fluid_of_state(world.get_state_world(front.0, front.1, front.2)),
            Some(FluidKind::Water),
            "la source remplace l'herbe"
        );
        assert!(
            world
                .pending_piston_drops
                .iter()
                .any(|(p, st)| *p == front && *st == grass),
            "butin du bloc remplacé mis en file : {:?}",
            world.pending_piston_drops
        );
        let events = take_dispenser_level_events();
        assert!(
            events.iter().any(|e| matches!(
                e,
                DispenserLevelEvent::BlockBreak { pos: p, state } if *p == front && *state == grass
            )),
            "levelEvent 2001 de casse : {events:?}"
        );
        super::super::forget(pos);
    }

    /// TNT : un `PrimedTnt` (fuse 80) est amorcé devant, l'item est consommé.
    #[test]
    fn dispenser_primes_tnt_in_front() {
        data();
        let _guard = super::super::test_lock();
        super::super::tnt::clear_primed();
        let mut world = empty_world(5);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        let tnt_block = crate::minecraft_data::id_by_name("tnt").unwrap();
        be.slots[0] = ItemStack::new(tnt_block, 1);
        place_dispenser(&mut world, pos, "north", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let primed = super::super::tnt::take_primed();
        assert_eq!(primed.len(), 1, "un TNT amorcé");
        assert_eq!(primed[0].fuse, super::super::tnt::TNT_FUSE);
        assert!((primed[0].position.x - 2.5).abs() < 1e-4);
        assert!((primed[0].position.z - 1.5).abs() < 1e-4, "devant au nord");
        assert_eq!(primed[0].position.y, 300.0);
        // `DispenseItemBehavior` de `Blocks.TNT` :
        // `gameEvent(null, ENTITY_PLACE, blockpos)` (pas de PRIME_FUSE).
        assert!(
            world.vibration_log.iter().any(|(_, event, p)| {
                *event == crate::world::game_event::GameEvent::EntityPlace
                    && p[0] == 2.5
                    && p[1] == 300.5
                    && p[2] == 1.5
            }),
            "ENTITY_PLACE au bloc devant : {:?}",
            world.vibration_log
        );
        assert!(
            !world
                .vibration_log
                .iter()
                .any(|(_, event, _)| *event == crate::world::game_event::GameEvent::PrimeFuse),
            "le distributeur n'émet pas PRIME_FUSE"
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "TNT consommé"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
    }

    /// Poudre d'os : la culture devant avance de 2 à 5 stades (bornée).
    #[test]
    fn dispenser_bone_meal_grows_crop() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(6);
        let pos = (1, 300, 2);
        let front = (2, 300, 2);
        world.set_block_world(
            front.0,
            front.1 - 1,
            front.2,
            crate::minecraft_data::id_by_name("farmland").unwrap(),
        );
        let wheat =
            crate::world::block::state_with(crate::world::chunk::BLOCK_WHEAT, &[("age", "0")])
                .unwrap();
        world.set_state_world(front.0, front.1, front.2, wheat);
        let mut be = DispenserState::new(false);
        be.slots[0] =
            ItemStack::new_item(crate::minecraft_data::item_id_u16("bone_meal").unwrap(), 1);
        place_dispenser(&mut world, pos, "east", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let age =
            crate::world::block::property(world.get_state_world(front.0, front.1, front.2), "age")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap();
        assert!((2..=5).contains(&age), "âge après poudre d'os : {age}");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "poudre d'os consommée"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
    }

    /// Seau vide : une source d'eau devant est retirée, le slot devient un
    /// seau d'eau.
    #[test]
    fn dispenser_bucket_picks_up_source() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(7);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        world.set_state_world(
            front.0,
            front.1,
            front.2,
            fluid_source_state(FluidKind::Water),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(crate::minecraft_data::item_id_u16("bucket").unwrap(), 1);
        place_dispenser(&mut world, pos, "south", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                let water = crate::minecraft_data::item_id_u16("water_bucket").unwrap();
                assert!(
                    d.slots[0].item && d.slots[0].id == water,
                    "seau d'eau rendu"
                );
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
    }

    /// Briquet : le TNT devant est amorcé (pas de feu posé).
    #[test]
    fn dispenser_flint_and_steel_primes_tnt() {
        data();
        let _guard = super::super::test_lock();
        super::super::tnt::clear_primed();
        let mut world = empty_world(8);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("tnt").unwrap(),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("flint_and_steel").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(super::super::tnt::take_primed().len(), 1, "TNT amorcé");
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::minecraft_data::id_by_name("tnt").unwrap(),
            "le bloc TNT reste (l'entité est posée à sa place)"
        );
        super::super::forget(pos);
    }

    /// Comportement par défaut : l'item est éjecté à 0.7 bloc, avec une
    /// vélocité orientée par `facing` (entité d'item en attente pour l'app).
    #[test]
    fn dispenser_default_ejects_item_entity() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(9);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        place_dispenser(&mut world, pos, "east", false, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let items = take_dispensed_items();
        assert_eq!(items.len(), 1, "une entité d'item éjectée");
        assert!(
            items[0].position.x > 3.1,
            "position 0.7 devant ({:?})",
            items[0].position
        );
        assert!(
            items[0].velocity.x > 0.1,
            "vélocité vers l'est ({:?})",
            items[0].velocity
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Goutteur : insère dans le conteneur devant quand il y en a un (coffre
    /// jamais ouvert → état créé), sinon éjecte comme le défaut.
    #[test]
    fn dropper_inserts_into_front_container_or_ejects() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(10);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        let mut be = DispenserState::new(true);
        be.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        place_dispenser(&mut world, pos, "south", true, be);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(take_dispensed_items().is_empty(), "pas d'entité : inséré");
        match super::super::get(front) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[0], ItemStack::new(BLOCK_STONE, 1), "1 item inséré");
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }

        // Plus de conteneur devant : éjection.
        world.set_block_world(front.0, front.1, front.2, crate::world::chunk::BLOCK_AIR);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            take_dispensed_items().len(),
            1,
            "le goutteur éjecte sans conteneur"
        );
        super::super::forget(pos);
        super::super::forget(front);
        clear_dispensed_items();
    }

    /// `getRandomSlot` : tirage pondéré — avec un seul slot non vide, il est
    /// toujours choisi ; sans item, `None`.
    #[test]
    fn random_slot_matches_vanilla_weighting() {
        let mut be = DispenserState::new(false);
        assert_eq!(be.random_slot(&mut 7), None, "vide");
        be.slots[3] = ItemStack::new(BLOCK_STONE, 1);
        for seed in 0..50 {
            assert_eq!(
                be.random_slot(&mut (seed | 1)),
                Some(3),
                "seul slot non vide"
            );
        }
    }

    /// Distribution (goutteur) dans un fourneau / fumoir / haut-fourneau
    /// jamais ouvert : `default_container` crée un `BlockEntity::Furnace` de
    /// la bonne variante et l'item arrive dans le slot d'entrée
    /// (non-régression fourneau, `BlockEntity::Furnace`).
    #[test]
    fn dropper_feeds_furnace_variants() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        use crate::container::furnace::FurnaceKind;
        let mut world = empty_world(31);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        for (block, kind) in [
            (crate::world::chunk::BLOCK_FURNACE, FurnaceKind::Furnace),
            (crate::world::chunk::BLOCK_SMOKER, FurnaceKind::Smoker),
            (
                crate::world::chunk::BLOCK_BLAST_FURNACE,
                FurnaceKind::BlastFurnace,
            ),
        ] {
            world.set_block_world(front.0, front.1, front.2, block);
            let mut be = DispenserState::new(true);
            be.slots[0] = ItemStack::new(BLOCK_STONE, 1);
            place_dispenser(&mut world, pos, "south", true, be);
            let mut dirty = Vec::new();
            assert!(dispense_from(&mut world, pos, &mut dirty));
            match super::super::take(front) {
                Some(BlockEntity::Furnace(f)) => {
                    assert_eq!(f.kind, kind, "variante du conteneur par défaut");
                    assert_eq!(
                        f.slots[crate::container::SLOT_INPUT].count, 1,
                        "item distribué dans l'entrée"
                    );
                }
                other => panic!("fourneau attendu, obtenu {other:?}"),
            }
            super::super::forget(pos);
        }
        clear_dispensed_items();
    }

    /// Distributeur vide : `dispense_from` ne fait rien (pas d'erreur) et
    /// conserve l'état.
    #[test]
    fn empty_dispenser_is_a_noop() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(11);
        let pos = (2, 300, 2);
        place_dispenser(&mut world, pos, "east", false, DispenserState::new(false));
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(super::super::is_registered(pos), "l'état est conservé");
        assert!(take_dispensed_items().is_empty());
        super::super::forget(pos);
    }

    /// `dispense_from` sur un autre bloc : `false` (tick orphelin).
    #[test]
    fn dispense_from_ignores_other_blocks() {
        data();
        let mut world = empty_world(12);
        world.set_block_world(2, 300, 2, BLOCK_STONE);
        let mut dirty = Vec::new();
        assert!(!dispense_from(&mut world, (2, 300, 2), &mut dirty));
    }

    /// Bouteille de verre : source d'eau → potion d'eau (méta `water`) sans
    /// vider la source ; ruche pleine → `honey_bottle`, miel à 0 et abeille
    /// libérée ; sinon éjectée.
    #[test]
    fn dispenser_glass_bottle_water_and_hive() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(21);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        world.set_state_world(
            front.0,
            front.1,
            front.2,
            fluid_source_state(FluidKind::Water),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("glass_bottle").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let potion_id = crate::minecraft_data::item_id_u16("potion").unwrap();
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(
                    d.slots[0].item && d.slots[0].id == potion_id,
                    "potion d'eau rendue"
                );
                assert_eq!(d.slots[0].count, 1);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        let metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        assert_eq!(
            metas
                .first()
                .and_then(|m| m.as_ref())
                .and_then(|m| m.potion.as_deref()),
            Some("water"),
            "Potions.WATER"
        );
        assert_eq!(
            fluid_of_state(world.get_state_world(front.0, front.1, front.2)),
            Some(FluidKind::Water),
            "la source d'eau n'est pas vidée"
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, name, _, _)| *name == "block.dispenser.dispense"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);

        // Ruche pleine devant : miel + abeille libérée + honey_level 0.
        let mut world = empty_world(22);
        let hive_block = crate::minecraft_data::id_by_name("beehive").unwrap();
        let hive_state =
            crate::world::block::state_with(hive_block, &[("honey_level", "5")]).unwrap();
        world.set_state_world(front.0, front.1, front.2, hive_state);
        let hive_pos = crate::world::gen::feature::Pos::new(front.0, front.1, front.2);
        crate::world::block_entity::beehive::set_honey_level(hive_pos, 5);
        let mut rng = 5u32;
        assert!(crate::world::block_entity::beehive::add_occupant(
            hive_pos,
            crate::entity::mob::Mob::new(
                crate::entity::registry::MobKind::Bee,
                Vector3::new(
                    front.0 as f32 + 0.5,
                    front.1 as f32 + 0.5,
                    front.2 as f32 + 0.5
                ),
                &mut rng,
            ),
            true
        ));
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("glass_bottle").unwrap(),
            2,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let honey_id = crate::minecraft_data::item_id_u16("honey_bottle").unwrap();
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                // Pile de 2 verres : 1 consommé, le miel rejoint un autre slot.
                assert_eq!(d.slots[0].count, 1);
                assert!(
                    d.slots
                        .iter()
                        .any(|s| s.item && s.id == honey_id && s.count == 1),
                    "honey_bottle ajouté au conteneur"
                );
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "honey_level"
            ),
            Some("0")
        );
        assert_eq!(
            crate::world::block_entity::beehive::honey_level(hive_pos),
            0
        );
        assert_eq!(world.take_dispenser_mobs().len(), 1, "abeille libérée");
        crate::world::block_entity::beehive::remove(hive_pos);
        super::super::forget(pos);
    }

    /// Cisailles : ruche pleine → 3 rayons de miel + durabilité ; sans ruche
    /// pleine, l'outil reste dans le distributeur et le son d'échec joue.
    #[test]
    fn dispenser_shears_harvests_honeycomb() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(23);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let hive_block = crate::minecraft_data::id_by_name("beehive").unwrap();
        let full =
            crate::world::block::state_with(hive_block, &[("honey_level", "5")]).unwrap();
        world.set_state_world(front.0, front.1, front.2, full);
        let hive_pos = crate::world::gen::feature::Pos::new(front.0, front.1, front.2);
        crate::world::block_entity::beehive::set_honey_level(hive_pos, 5);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("shears").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let items = take_dispensed_items();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].item_id,
            crate::minecraft_data::item_id_u16("honeycomb").unwrap()
        );
        assert_eq!(items[0].count, 3, "3 rayons de miel");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 1, "1 de durabilité");
                assert_eq!(d.slots[0].count, 1, "les cisailles restent");
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "honey_level"
            ),
            Some("0")
        );
        let sounds = world.take_dispenser_sounds();
        assert!(
            sounds.iter().any(|(_, n, _, _)| *n == "block.beehive.shear"),
            "son des cisailles"
        );
        super::super::forget(pos);
        crate::world::block_entity::beehive::remove(hive_pos);

        // Ruche vide : échec, aucune éjection, outil intact.
        clear_dispensed_items();
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("shears").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(take_dispensed_items().is_empty(), "rien d'éjecté");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 0, "outil non usé");
                assert_eq!(d.slots[0].count, 1);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "block.dispenser.fail"));
        super::super::forget(pos);
    }

    /// Pierre lumineuse : charge une ancre de réapparition ; pleine, rien
    /// n'est consommé ni éjecté (son d'échec).
    #[test]
    fn dispenser_glowstone_charges_anchor() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(24);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let anchor = crate::minecraft_data::id_by_name("respawn_anchor").unwrap();
        let empty = crate::world::block::state_with(anchor, &[("charges", "0")]).unwrap();
        world.set_state_world(front.0, front.1, front.2, empty);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("glowstone").unwrap(),
            2,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "charges"
            ),
            Some("1")
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "block.respawn_anchor.charge"));
        super::super::forget(pos);

        // Ancre pleine : échec sans consommation ni éjection.
        let full = crate::world::block::state_with(anchor, &[("charges", "4")]).unwrap();
        world.set_state_world(front.0, front.1, front.2, full);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("glowstone").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(take_dispensed_items().is_empty(), "rien d'éjecté");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "block.dispenser.fail"));
        super::super::forget(pos);
    }

    /// Rayon de miel : cire un bloc de cuivre en conservant ses propriétés ;
    /// devant un bloc non ciré, il est éjecté.
    #[test]
    fn dispenser_honeycomb_waxes_copper() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(25);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let copper = crate::minecraft_data::id_by_name("copper_block").unwrap();
        world.set_block_world(front.0, front.1, front.2, copper);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("honeycomb").unwrap(),
            2,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(
                world.get_state_world(front.0, front.1, front.2)
            )),
            "waxed_copper_block"
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "item.honeycomb.wax_on"));
        super::super::forget(pos);

        // Dalle de cuivre : les propriétés `type`/`waterlogged` sont gardées.
        let slab = crate::minecraft_data::id_by_name("cut_copper_slab").unwrap();
        let slab_state = crate::world::block::state_with(
            slab,
            &[("type", "top"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, slab_state);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("honeycomb").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let state = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
            "waxed_cut_copper_slab"
        );
        assert_eq!(crate::world::block::property(state, "type"), Some("top"));
        super::super::forget(pos);

        // Bloc non ciré : éjecté par défaut.
        clear_dispensed_items();
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("honeycomb").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(take_dispensed_items().len(), 1, "rayon éjecté");
        super::super::forget(pos);
    }

    /// Seau de neige poudreuse : posé dans un air strict, sinon éjecté.
    #[test]
    fn dispenser_powder_snow_bucket_places_block() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(26);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("powder_snow_bucket").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::gen::blocks::BLOCK_POWDER_SNOW
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                let bucket = crate::minecraft_data::item_id_u16("bucket").unwrap();
                assert!(d.slots[0].item && d.slots[0].id == bucket, "seau vide rendu");
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // Bloc occupé : le seau est éjecté sans modifier le bloc.
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("powder_snow_bucket").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(take_dispensed_items().len(), 1, "seau éjecté");
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            BLOCK_STONE
        );
        super::super::forget(pos);
    }

    /// Briquet : allume feu de camp et bougie éteints (durabilité -1), échoue
    /// sans éjecter devant un bloc ininflammable.
    #[test]
    fn dispenser_flint_lights_campfire_and_candle() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(27);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let campfire = crate::minecraft_data::id_by_name("campfire").unwrap();
        let unlit =
            crate::world::block::state_with(campfire, &[("lit", "false")]).unwrap();
        world.set_state_world(front.0, front.1, front.2, unlit);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("flint_and_steel").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "lit"
            ),
            Some("true")
        );
        match super::super::take(front) {
            Some(BlockEntity::Campfire(c)) => assert!(c.is_lit(), "block entity allumé"),
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 1, "briquet usé, pas consommé");
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(front);
        super::super::forget(pos);

        // Bougie éteinte.
        let candle = crate::minecraft_data::id_by_name("candle").unwrap();
        let unlit = crate::world::block::state_with(
            candle,
            &[("candles", "1"), ("lit", "false"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, unlit);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("flint_and_steel").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "lit"
            ),
            Some("true")
        );
        super::super::forget(pos);

        // Échec : bloc ininflammable, aucun feu possible.
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        world.set_block_world(front.0, front.1 - 1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("flint_and_steel").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(take_dispensed_items().is_empty(), "rien d'éjecté");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].damage, 0),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "block.dispenser.fail"));
        super::super::forget(pos);
    }

    /// Conteneur vide : son `block.dispenser.fail` ; distribution normale :
    /// `block.dispenser.dispense` (levelEvent 1000/1001).
    #[test]
    fn dispenser_plays_dispense_sounds() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(28);
        let pos = (2, 300, 2);
        place_dispenser(&mut world, pos, "south", false, DispenserState::new(false));
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.take_dispenser_sounds(),
            vec![(pos, "block.dispenser.fail", 1.0, 1.0)]
        );
        super::super::forget(pos);

        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.take_dispenser_sounds(),
            vec![(pos, "block.dispenser.dispense", 1.0, 1.0)]
        );
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Potions jetables/persistantes (contenu NBT conservé) et bouteille
    /// d'expérience : projectiles tirés vers `facing`, item consommé, son
    /// `block.dispenser.launch`.
    #[test]
    fn dispenser_throws_potions_and_experience_bottle() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        let mut world = empty_world(29);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("splash_potion").unwrap(),
            2,
        );
        place_dispenser(&mut world, pos, "east", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("swiftness".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        assert_eq!(projs[0].kind, ProjectileKind::Potion);
        let contents = projs[0].potion.as_ref().expect("contenu de potion");
        assert_eq!(contents.potion, "swiftness");
        assert!(!contents.lingering, "potion jetable");
        assert!(projs[0].velocity.x > 1.0, "tir vers l'est");
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "block.dispenser.launch"));
        assert_eq!(
            super::super::take(pos)
                .map(|be| match be {
                    BlockEntity::Dispenser(d) => d.slots[0].count,
                    _ => 255,
                })
                .unwrap(),
            1,
            "une potion consommée"
        );
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);

        // Potion persistante : `lingering = true`.
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("lingering_potion").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "east", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("poison".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        let contents = projs[0].potion.as_ref().unwrap();
        assert_eq!(contents.potion, "poison");
        assert!(contents.lingering, "potion persistante");
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);

        // Bouteille d'expérience.
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("experience_bottle").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        assert_eq!(projs[0].kind, ProjectileKind::ExperienceBottle);
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Potion d'eau : terre → boue et bouteille vide rendue ; potion non-eau
    /// ou bloc non convertible → potion éjectée.
    #[test]
    fn dispenser_water_potion_turns_dirt_to_mud() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(30);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        world.set_block_world(front.0, front.1, front.2, dirt);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("potion").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("water".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(
                world.get_state_world(front.0, front.1, front.2)
            )),
            "mud"
        );
        let glass = crate::minecraft_data::item_id_u16("glass_bottle").unwrap();
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(
                    d.slots[0].item && d.slots[0].id == glass,
                    "bouteille vide rendue"
                );
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(_, n, _, _)| *n == "item.bottle.empty"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);

        // Potion non-eau : pas de conversion, potion éjectée.
        clear_dispensed_items();
        world.set_block_world(front.0, front.1, front.2, dirt);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("potion").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("swiftness".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(world.get_block_world(front.0, front.1, front.2), dirt);
        assert_eq!(take_dispensed_items().len(), 1, "potion éjectée");
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
    }

    /// Œuf de spawn : le mob (`MobKind` du registre) naît au centre du bloc
    /// devant (`EntityType.spawn` : x+0.5, y du bloc, z+0.5), 1 œuf consommé,
    /// son `block.dispenser.dispense` (levelEvent 1000), file dédiée
    /// `pending_dispenser_spawn_eggs` (pas la file des abeilles).
    #[test]
    fn dispenser_spawn_egg_spawns_mob_in_front() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let mut world = empty_world(30);
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let egg = crate::minecraft_data::item_id_u16("zombie_spawn_egg")
            .expect("zombie_spawn_egg au registre");
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(egg, 2);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));

        let eggs = world.take_dispenser_spawn_eggs();
        assert_eq!(eggs.len(), 1, "un mob créé");
        assert_eq!(eggs[0].kind, crate::entity::registry::MobKind::Zombie);
        assert!((eggs[0].position.x - (front.0 as f32 + 0.5)).abs() < 1e-4);
        assert!((eggs[0].position.y - front.1 as f32).abs() < 1e-4);
        assert!((eggs[0].position.z - (front.2 as f32 + 0.5)).abs() < 1e-4);
        assert!(
            world.take_dispenser_mobs().is_empty(),
            "file des abeilles intacte"
        );
        let sounds = world.take_dispenser_sounds();
        assert!(
            sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"),
            "son levelEvent 1000 ({sounds:?})"
        );
        assert!(take_dispensed_items().is_empty(), "aucun item éjecté");
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].count, 1, "1 œuf consommé");
                assert!(d.slots[0].item && d.slots[0].id == egg);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Cisailles sans ruche pleine : le module met en file une demande de
    /// tonte (`DispenserShearRequest` : distributeur, bloc devant, slot) et
    /// conserve le comportement d'échec par défaut (son `block.dispenser.fail`,
    /// cisailles intactes) ; l'app la résout sur ses moutons.
    #[test]
    fn dispenser_shears_queues_sheep_shear_request() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(31);
        let pos = (2, 300, 2);
        let front = (2, 300, 3);
        let mut be = DispenserState::new(false);
        be.slots[0] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("shears").unwrap(),
            1,
        );
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let requests = world.take_dispenser_shears();
        assert_eq!(
            requests,
            vec![DispenserShearRequest {
                dispenser: pos,
                front,
                slot: 0,
            }]
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 0, "outil intact sans résolution");
                assert_eq!(d.slots[0].count, 1);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
    }

    fn named_item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item {name} absent du registre"));
        ItemStack::new_item(id, count)
    }

    /// Fusée de feu d'artifice : lancée même sans NBT `Fireworks` (`Flight = 0`,
    /// `shotAtAngle = true`, vitesse 0.5 + dispersion, position
    /// `setEntityPokingOutOfBlock`), son 1004 `entity.firework_rocket.shoot`,
    /// item consommé ; avec NBT `Fireworks` (`Flight = 2`), durée de vie
    /// `30..=40` et NBT conservé sur le projectile.
    #[test]
    fn dispenser_launches_firework_with_or_without_nbt() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        clear_dispensed_items();
        let mut world = empty_world(40);
        let pos = (2, 320, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("firework_rocket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        crate::container::clear_block_entity_meta(pos);

        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1, "une fusée");
        let p = &projs[0];
        assert_eq!(p.kind, ProjectileKind::FireworkRocket);
        assert!(p.shot_at_angle, "shotAtAngle = true");
        assert!(p.fireworks.is_none(), "pas de NBT Fireworks");
        assert!(
            (p.velocity.x - 0.5).abs() < 0.03 && p.velocity.x > 0.4,
            "vitesse 0.5 vers l'est ({:?})",
            p.velocity
        );
        assert!(
            (p.position.x - (2.5 + 0.375_01)).abs() < 1e-3,
            "x poking out ({:?})",
            p.position
        );
        assert!(
            (p.position.y - (320.5 - 0.125)).abs() < 1e-3,
            "y poking out ({:?})",
            p.position
        );
        assert!((p.position.z - 2.5).abs() < 1e-3);
        assert!(
            (10..=21).contains(&p.lifetime),
            "durée sans Flight : 10 + rand(6) + rand(7) ({})",
            p.lifetime
        );
        let sounds = world.take_dispenser_sounds();
        assert!(
            sounds.iter().any(|(p, n, v, pitch)| *p == pos
                && *n == "entity.firework_rocket.shoot"
                && (*v - 1.0).abs() < 1e-4
                && (*pitch - 1.2).abs() < 1e-4),
            "levelEvent 1004 ({sounds:?})"
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "fusée consommée"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // NBT `Fireworks` avec Flight = 2 : durée 30..40, NBT conservé.
        projectile::clear_projectiles();
        let mut world = empty_world(41);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("firework_rocket", 1);
        place_dispenser(&mut world, pos, "up", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.fireworks = Some(crate::minecraft_data::Fireworks::new(2, Vec::new()));
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        let p = &projs[0];
        assert_eq!(p.fireworks.as_ref().map(|f| f.flight), Some(2));
        assert!(
            (30..=40).contains(&p.lifetime),
            "durée avec Flight 2 ({})",
            p.lifetime
        );
        assert!(p.velocity.y > 0.45, "tir vers le haut ({:?})", p.velocity);
        crate::container::clear_block_entity_meta(pos);
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Charge de feu : `SmallFireball` (et non allumage) à
    /// `getDispensePosition + 0.3 dir`, puissance normalisée × 0.1, vélocité
    /// initiale nulle, son 1018 `entity.blaze.shoot` volume 2.
    #[test]
    fn dispenser_fire_charge_shoots_small_fireball() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        let mut world = empty_world(42);
        let pos = (2, 320, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("fire_charge", 2);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1, "une boule de feu");
        let p = &projs[0];
        assert_eq!(p.kind, ProjectileKind::SmallFireball);
        assert!(p.velocity.magnitude() < 1e-4, "vélocité initiale nulle");
        assert!(
            (p.position.x - 3.5).abs() < 1e-4
                && (p.position.y - 320.5).abs() < 1e-4
                && (p.position.z - 2.5).abs() < 1e-4,
            "position dispense + 0.3 dir ({:?})",
            p.position
        );
        assert!(
            (p.fireball_power.magnitude() - 0.1).abs() < 1e-3 && p.fireball_power.x > 0.0,
            "puissance normalisée × 0.1 ({:?})",
            p.fireball_power
        );
        let sounds = world.take_dispenser_sounds();
        assert!(
            sounds.iter().any(|(p, n, v, pitch)| *p == pos
                && *n == "entity.blaze.shoot"
                && (*v - 2.0).abs() < 1e-4
                && (0.8..=1.2).contains(pitch)),
            "levelEvent 1018 ({sounds:?})"
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].count, 1, "1 charge consommée")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Bateaux : sur l'eau (ou dans l'air au-dessus de l'eau) un `Boat` est
    /// mis en file à `centre + 1.25 dir` (Y +1 sur l'eau, +0 au-dessus), avec
    /// le lacet de `Direction.toYRot` converti ; coffre et radeau bambou
    /// conservés ; sur terre, éjection par défaut.
    #[test]
    fn dispenser_boat_on_water_places_boat_else_ejects() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let pos = (2, 320, 2);
        let front = (3, 320, 2);

        // Eau devant : y + 1, yaw est → 0 moteur.
        let mut world = empty_world(43);
        world.set_state_world(
            front.0,
            front.1,
            front.2,
            fluid_source_state(FluidKind::Water),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("oak_boat", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let boats = world.take_dispenser_boats();
        assert_eq!(boats.len(), 1, "un bateau");
        let boat = &boats[0];
        assert_eq!(boat.kind, BoatKind::Oak);
        assert!(!boat.chest);
        assert!(
            (boat.position.x - 3.75).abs() < 1e-4
                && (boat.position.y - 321.5).abs() < 1e-4
                && (boat.position.z - 2.5).abs() < 1e-4,
            "position du bateau ({:?})",
            boat.position
        );
        assert!((boat.yaw - 0.0).abs() < 1e-4, "yaw est ({})", boat.yaw);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        // Coffre bambou, air devant + eau dessous : d4 = 0, y = source.y.
        // Face sud : le bloc devant est (2, 320, 3).
        let front_south = (2, 320, 3);
        world.set_block_world(
            front_south.0,
            front_south.1,
            front_south.2,
            crate::world::chunk::BLOCK_AIR,
        );
        world.set_state_world(
            front_south.0,
            front_south.1 - 1,
            front_south.2,
            fluid_source_state(FluidKind::Water),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bamboo_chest_raft", 1);
        place_dispenser(&mut world, pos, "south", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let boats = world.take_dispenser_boats();
        assert_eq!(boats.len(), 1);
        assert_eq!(boats[0].kind, BoatKind::Bamboo);
        assert!(boats[0].chest, "bamboo_chest_raft → ChestBoat");
        assert!(
            (boats[0].position.x - 2.5).abs() < 1e-4
                && (boats[0].position.y - 320.5).abs() < 1e-4
                && (boats[0].position.z - 3.75).abs() < 1e-4,
            "bateau au sud ({:?})",
            boats[0].position
        );
        assert!((boats[0].yaw - 90.0).abs() < 1e-4, "yaw sud → 90 moteur");
        super::super::forget(pos);

        // Terre ferme : éjection par défaut de l'item.
        clear_dispensed_items();
        let mut world = empty_world(44);
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("oak_boat", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(world.take_dispenser_boats().is_empty(), "pas de bateau");
        assert_eq!(take_dispensed_items().len(), 1, "item bateau éjecté");
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Wagonnets : sur rail (shape non ascendante → +0.1) un `Minecart` est
    /// mis en file à `source + 1.125 dir` ; sans rail, éjection par défaut.
    #[test]
    fn dispenser_minecart_places_on_rail_else_ejects() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let pos = (2, 320, 2);
        let front = (3, 320, 2);
        let mut world = empty_world(45);
        let rail = crate::minecraft_data::id_by_name("rail").expect("rail");
        let rail_state = crate::world::block::state_with(
            rail,
            &[("shape", "north_south"), ("powered", "false"), ("waterlogged", "false")],
        )
        .unwrap_or_else(|| crate::world::block::default_state(rail));
        world.set_state_world(front.0, front.1, front.2, rail_state);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("chest_minecart", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let carts = world.take_dispenser_minecarts();
        assert_eq!(carts.len(), 1, "un wagonnet");
        assert_eq!(carts[0].kind, MinecartKind::Chest);
        assert!(
            (carts[0].position.x - 3.625).abs() < 1e-4
                && (carts[0].position.y - 320.1).abs() < 1e-4
                && (carts[0].position.z - 2.5).abs() < 1e-4,
            "position sur rail ({:?})",
            carts[0].position
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // Air devant, sol sans rail dessous : éjection.
        clear_dispensed_items();
        let mut world = empty_world(46);
        world.set_block_world(front.0, front.1 - 1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("minecart", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(world.take_dispenser_minecarts().is_empty());
        assert_eq!(take_dispensed_items().len(), 1, "wagonnet éjecté");
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Armor stand : posé au centre du bloc devant, yaw `toYRot` converti,
    /// file `pending_dispenser_armor_stands`, item consommé, son 1000.
    #[test]
    fn dispenser_places_armor_stand_in_front() {
        data();
        let _guard = super::super::test_lock();
        let mut world = empty_world(47);
        let pos = (2, 320, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("armor_stand", 1);
        place_dispenser(&mut world, pos, "north", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let stands = world.take_dispenser_armor_stands();
        assert_eq!(stands.len(), 1);
        let stand = &stands[0];
        assert!(
            (stand.position.x - 2.5).abs() < 1e-4
                && (stand.position.y - 320.0).abs() < 1e-4
                && (stand.position.z - 1.5).abs() < 1e-4,
            "centre du bloc au nord ({:?})",
            stand.position
        );
        // `Direction.toYRot()` nord = 180 → moteur 270.
        assert!((stand.yaw - 270.0).abs() < 1e-4, "yaw nord ({})", stand.yaw);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
    }

    /// Armures/têtes : le comportement est différé vers l'app (armor stands) ;
    /// une armure garde le son `dispense` et laisse la pile en attente, une
    /// tête optionnelle met `fail` en file et conserve la pile. La métadonnée
    /// du slot suit la demande ; selle/armure/tapis/coffre mettent en file
    /// l'action correspondante avec le son `dispense`.
    #[test]
    fn dispenser_armor_heads_and_mob_equipment_queue_requests() {
        data();
        let _guard = super::super::test_lock();
        let pos = (2, 320, 2);
        let front = (3, 320, 2);
        let mut world = empty_world(48);

        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("diamond_helmet", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.custom_name = Some("Casque test".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let requests = world.take_dispenser_armor();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].front, front);
        assert_eq!(requests[0].equip_slot, DispenserEquipSlot::Head);
        assert!(!requests[0].optional);
        assert_eq!(
            requests[0].meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Casque test")
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].count, 1, "pile intacte en attente de l'app")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        crate::container::clear_block_entity_meta(pos);

        // Tête optionnelle (`creeper_head`) → fail + pile conservée.
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("creeper_head", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let requests = world.take_dispenser_armor();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].optional);
        assert_eq!(requests[0].equip_slot, DispenserEquipSlot::Head);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].count, 1, "tête conservée en cas d'échec")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Équipements de monture : chaque item met en file son action.
        for (item, check) in [
            ("saddle", 0u8),
            ("golden_horse_armor", 1),
            ("red_carpet", 2),
            ("chest", 3),
        ] {
            let mut be = DispenserState::new(false);
            be.slots[0] = named_item(item, 1);
            place_dispenser(&mut world, pos, "east", false, be);
            let mut dirty = Vec::new();
            assert!(dispense_from(&mut world, pos, &mut dirty));
            let reqs = world.take_dispenser_mob_equip();
            assert_eq!(reqs.len(), 1, "{item}");
            match (check, reqs[0].action) {
                (0, DispenserMobEquip::Saddle) => {}
                (1, DispenserMobEquip::HorseArmor(HorseArmor::Gold)) => {}
                (2, DispenserMobEquip::Carpet(SheepColor::Red)) => {}
                (3, DispenserMobEquip::Chest) => {}
                (_, other) => panic!("action inattendue pour {item}: {other:?}"),
            }
            assert!(world
                .take_dispenser_sounds()
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        }
        super::super::forget(pos);
    }

    /// Citrouille sculptée : motif golem de neige (2 blocs de neige sous la
    /// citrouille) → pose, golem au centre du bloc de neige du bas (`y+0.05`),
    /// motif nettoyé ; motif golem de fer (3 blocs au milieu + 1 au centre
    /// dessous, orientation `forwards = South`, `up = Up`) → golem de fer
    /// `player_created` ; sans motif → repli armure optionnelle (échec).
    #[test]
    fn dispenser_carved_pumpkin_spawns_golems_or_falls_back() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        let pos = (2, 320, 2);
        let front = (3, 320, 2);

        // Golem de neige.
        let mut world = empty_world(49);
        let snow = crate::minecraft_data::id_by_name("snow_block").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, snow);
        world.set_block_world(front.0, front.1 - 2, front.2, snow);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("carved_pumpkin", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        // `clearPatternBlocks` efface tout le motif, citrouille comprise.
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(front.0, front.1, front.2)
            )),
            "air"
        );
        assert_eq!(
            world.get_block_world(front.0, front.1 - 1, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        assert_eq!(
            world.get_block_world(front.0, front.1 - 2, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        let mobs = world.take_dispenser_pattern_mobs();
        assert_eq!(mobs.len(), 1, "un golem de neige");
        assert_eq!(mobs[0].kind, crate::entity::registry::MobKind::SnowGolem);
        assert!(
            (mobs[0].position.x - (front.0 as f32 + 0.5)).abs() < 1e-4
                && (mobs[0].position.y - (front.1 as f32 - 2.0 + 0.05)).abs() < 1e-4
                && (mobs[0].position.z - (front.2 as f32 + 0.5)).abs() < 1e-4,
            "position du golem de neige ({:?})",
            mobs[0].position
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        assert!(take_dispensed_items().is_empty());
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // Golem de fer : citrouille en (3,320,2), 3 blocs de fer en y=319 aux
        // x=2..4, un bloc de fer en (3,318,2) ; le distributeur est au-dessus
        // (facing down) pour ne pas occuper une case d'air du motif.
        let mut world = empty_world(50);
        let iron = crate::minecraft_data::id_by_name("iron_block").unwrap();
        for dx in -1..=1 {
            world.set_block_world(front.0 + dx, front.1 - 1, front.2, iron);
        }
        world.set_block_world(front.0, front.1 - 2, front.2, iron);
        let dispenser_pos = (front.0, front.1 + 1, front.2);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("carved_pumpkin", 1);
        place_dispenser(&mut world, dispenser_pos, "down", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, dispenser_pos, &mut dirty));
        let mobs = world.take_dispenser_pattern_mobs();
        assert_eq!(mobs.len(), 1, "un golem de fer");
        assert_eq!(mobs[0].kind, crate::entity::registry::MobKind::IronGolem);
        assert_eq!(
            mobs[0].iron_golem.map(|g| g.player_created),
            Some(true),
            "IronGolem.setPlayerCreated(true)"
        );
        assert!(
            (mobs[0].position.x - (front.0 as f32 + 0.5)).abs() < 1e-4
                && (mobs[0].position.y - (front.1 as f32 - 2.0 + 0.05)).abs() < 1e-4
                && (mobs[0].position.z - (front.2 as f32 + 0.5)).abs() < 1e-4
        );
        for dx in -1..=1 {
            assert_eq!(
                world.get_block_world(front.0 + dx, front.1 - 1, front.2),
                crate::world::chunk::BLOCK_AIR
            );
        }
        assert_eq!(
            world.get_block_world(front.0, front.1 - 2, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        super::super::forget(dispenser_pos);

        // Sans motif : repli `ArmorItem.dispenseArmor` optionnel (fail, item
        // conservé, aucune pose, aucune demande d'éjection).
        clear_dispensed_items();
        let mut world = empty_world(51);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("carved_pumpkin", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        let reqs = world.take_dispenser_armor();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].optional);
        assert_eq!(reqs[0].equip_slot, DispenserEquipSlot::Head);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        assert!(take_dispensed_items().is_empty());
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Tête de wither : sur motif de base (soul sand/soil) et case vide, pose
    /// la tête avec `rotation` Vanilla (est → 12), motif complet → wither au
    /// centre de la base et nettoyage ; sans motif de base, repli armure
    /// optionnelle.
    #[test]
    fn dispenser_wither_skull_places_and_spawns_wither() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();

        // Base seule (pas de motif complet) : pose la tête, pas de wither.
        let front = (10, 320, 10);
        let pos = (9, 320, 10);
        let soul = crate::minecraft_data::id_by_name("soul_sand").unwrap();
        let mut world = empty_world(52);
        for dx in 0..=2 {
            world.set_block_world(front.0 + dx, front.1 - 1, front.2, soul);
        }
        world.set_block_world(front.0 + 1, front.1 - 2, front.2, soul);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("wither_skeleton_skull", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let state = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(state)),
            "wither_skeleton_skull"
        );
        assert_eq!(
            crate::world::block::property(state, "rotation"),
            Some("12"),
            "RotationSegment.convertToSegment(EAST)"
        );
        assert!(
            world.take_dispenser_pattern_mobs().is_empty(),
            "1 seule tête : pas de wither"
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);

        // Motif complet : 2 autres têtes + base en croix → wither.
        let mut world = empty_world(53);
        let skull = crate::minecraft_data::id_by_name("wither_skeleton_skull").unwrap();
        for dx in 1..=2 {
            world.set_block_world(front.0 + dx, front.1, front.2, skull);
        }
        for dx in 0..=2 {
            world.set_block_world(front.0 + dx, front.1 - 1, front.2, soul);
        }
        world.set_block_world(front.0 + 1, front.1 - 2, front.2, soul);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("wither_skeleton_skull", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let mobs = world.take_dispenser_pattern_mobs();
        assert_eq!(mobs.len(), 1, "un wither");
        assert_eq!(mobs[0].kind, crate::entity::registry::MobKind::Wither);
        assert!(
            (mobs[0].position.x - (front.0 as f32 + 1.5)).abs() < 1e-4
                && (mobs[0].position.y - (front.1 as f32 - 2.0 + 0.55)).abs() < 1e-4
                && (mobs[0].position.z - (front.2 as f32 + 0.5)).abs() < 1e-4,
            "position du wither ({:?})",
            mobs[0].position
        );
        assert!((mobs[0].yaw - 180.0).abs() < 1e-4, "yaw du motif ({})", mobs[0].yaw);
        for dx in 0..=2 {
            assert_eq!(
                world.get_block_world(front.0 + dx, front.1, front.2),
                crate::world::chunk::BLOCK_AIR,
                "têtes du motif nettoyées"
            );
            assert_eq!(
                world.get_block_world(front.0 + dx, front.1 - 1, front.2),
                crate::world::chunk::BLOCK_AIR,
                "base du motif nettoyée"
            );
        }
        assert_eq!(
            world.get_block_world(front.0 + 1, front.1 - 2, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        super::super::forget(pos);

        // Sans base : repli armure optionnelle (fail, pile conservée).
        let mut world = empty_world(54);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("wither_skeleton_skull", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        assert_eq!(world.take_dispenser_armor().len(), 1);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Flèches trempée et spectrale : `apply_arrow_item` conserve la potion et
    /// les effets personnalisés de `tipped_arrow` (ramassage rendu en
    /// `tipped_arrow` avec son NBT) et produit un `SpectralArrow` pour
    /// `spectral_arrow` ; son de lancement et item consommé.
    #[test]
    fn dispenser_tipped_and_spectral_arrows_carry_item_effects() {
        data();
        let _guard = super::super::test_lock();
        projectile::clear_projectiles();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let mut world = empty_world(70);
        let pos = (2, 300, 2);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("tipped_arrow", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("swiftness".to_string());
        meta.custom_potion_effects =
            vec![crate::minecraft_data::PotionEffectInstance::new(
                1, 200, 0, false, true,
            )];
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        let p = &projs[0];
        assert_eq!(p.kind, ProjectileKind::Arrow);
        let contents = p.arrow_potion.as_ref().expect("potion de flèche trempée");
        assert_eq!(contents.potion, "swiftness");
        assert_eq!(contents.custom_effects.len(), 1);
        let pickup = p.pickup_arrow_stack().expect("flèche trempée ramassable");
        assert_eq!(
            pickup.0,
            crate::minecraft_data::item_id_u16("tipped_arrow").unwrap()
        );
        let picked_meta = pickup.1.expect("métadonnées au ramassage");
        assert_eq!(picked_meta.potion.as_deref(), Some("swiftness"));
        assert_eq!(picked_meta.custom_potion_effects.len(), 1);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.launch"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
        projectile::clear_projectiles();

        // Flèche spectrale : `SpectralArrow` + pickup `spectral_arrow`.
        let mut world = empty_world(71);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("spectral_arrow", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let projs = projectile::take_projectiles();
        assert_eq!(projs.len(), 1);
        let p = &projs[0];
        assert_eq!(p.kind, ProjectileKind::SpectralArrow);
        assert!(p.arrow_potion.is_none(), "une flèche spectrale n'a pas de potion");
        assert_eq!(p.spectral_duration, projectile::SPECTRAL_ARROW_GLOWING_DURATION);
        let pickup = p.pickup_arrow_stack().expect("flèche spectrale ramassable");
        assert_eq!(
            pickup.0,
            crate::minecraft_data::item_id_u16("spectral_arrow").unwrap()
        );
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        projectile::clear_projectiles();
    }

    /// Boîte de shulker : pose le bloc coloré devant avec `facing` = direction
    /// du distributeur si la case dessous est vide (sinon `up`), restaure les
    /// `BlockEntityTag.Items` et le nom personnalisé, joue `block.stone.place`
    /// + `block.dispenser.dispense` et consomme 1 boîte ; cible non
    /// remplaçable → pile conservée + `fail`.
    #[test]
    fn dispenser_shulker_box_places_with_contents_and_custom_name() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.custom_name = Some("Boîte rouge".to_string());
        meta.block_entity_items = vec![crate::minecraft_data::BlockEntityItem {
            slot: 3,
            id: "minecraft:diamond".to_string(),
            count: 5,
            damage: 0,
            meta: None,
            raw_tag: None,
        }];

        let mut world = empty_world(72);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("red_shulker_box", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        crate::container::store_block_entity_meta(pos, vec![Some(meta.clone())]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(front.0, front.1, front.2)
            )),
            "red_shulker_box"
        );
        let state = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(crate::world::block::property(state, "facing"), Some("east"));
        match super::super::take(front) {
            Some(BlockEntity::ShulkerBox(s)) => {
                assert_eq!(s.custom_name.as_deref(), Some("Boîte rouge"));
                let diamond = crate::minecraft_data::item_id_u16("diamond").unwrap();
                assert!(
                    s.slots[3].item && s.slots[3].id == diamond && s.slots[3].count == 5,
                    "contenu restauré dans le slot 3 ({:?})",
                    s.slots[3]
                );
            }
            other => panic!("boîte de shulker attendue, obtenu {other:?}"),
        }
        let sounds = world.take_dispenser_sounds();
        assert!(
            sounds
                .iter()
                .any(|(p, n, v, pitch)| *p == front
                    && *n == "block.stone.place"
                    && (*v - 1.0).abs() < 1e-4
                    && (*pitch - 0.8).abs() < 1e-4),
            "son de pose BlockItem.place ({sounds:?})"
        );
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "boîte consommée"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);

        // Case dessous non vide : orientation `up`.
        let mut world = empty_world(73);
        world.set_block_world(front.0, front.1 - 1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("shulker_box", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "facing"
            ),
            Some("up"),
            "direction1 = UP si le dessous n'est pas vide"
        );
        super::super::forget(front);
        super::super::forget(pos);

        // Cible non remplaçable : échec optionnel, pile conservée, fail.
        let mut world = empty_world(74);
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("shulker_box", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(world.get_block_world(front.0, front.1, front.2), BLOCK_STONE);
        assert!(take_dispensed_items().is_empty());
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_level_events();
    }

    /// Seaux de mobs : l'eau est posée devant, le mob naît au centre du bloc
    /// devant (`pending_dispenser_spawn_eggs`), le seau devient vide et le son
    /// de vidage dédié est joué ; cible pleine → éjection par défaut.
    #[test]
    fn dispenser_mob_buckets_spawn_in_front_and_empty_into_water() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let bucket = crate::minecraft_data::item_id_u16("bucket").unwrap();
        for (item, kind, sound) in [
            ("pufferfish_bucket", MobKind::Pufferfish, "item.bucket.empty_fish"),
            ("salmon_bucket", MobKind::Salmon, "item.bucket.empty_fish"),
            ("cod_bucket", MobKind::Cod, "item.bucket.empty_fish"),
            ("tropical_fish_bucket", MobKind::TropicalFish, "item.bucket.empty_fish"),
            ("axolotl_bucket", MobKind::Axolotl, "item.bucket.empty_axolotl"),
            ("tadpole_bucket", MobKind::Tadpole, "item.bucket.empty_tadpole"),
        ] {
            let mut world = empty_world(75);
            let mut be = DispenserState::new(false);
            be.slots[0] = named_item(item, 1);
            place_dispenser(&mut world, pos, "east", false, be);
            let mut dirty = Vec::new();
            assert!(dispense_from(&mut world, pos, &mut dirty), "{item}");
            assert_eq!(
                fluid_of_state(world.get_state_world(front.0, front.1, front.2)),
                Some(FluidKind::Water),
                "{item} : eau posée devant"
            );
            let mobs = world.take_dispenser_spawn_eggs();
            assert_eq!(mobs.len(), 1, "{item} : un mob");
            assert_eq!(mobs[0].kind, kind, "{item}");
            assert!(
                (mobs[0].position.x - (front.0 as f32 + 0.5)).abs() < 1e-4
                    && (mobs[0].position.y - front.1 as f32).abs() < 1e-4
                    && (mobs[0].position.z - (front.2 as f32 + 0.5)).abs() < 1e-4,
                "{item} : position devant ({:?})",
                mobs[0].position
            );
            let sounds = world.take_dispenser_sounds();
            assert!(
                sounds
                    .iter()
                    .any(|(p, n, v, pitch)| *p == front
                        && *n == sound
                        && (*v - 1.0).abs() < 1e-4
                        && (*pitch - 1.0).abs() < 1e-4),
                "{item} : son de vidage ({sounds:?})"
            );
            assert!(sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
            match super::super::take(pos) {
                Some(BlockEntity::Dispenser(d)) => {
                    assert!(d.slots[0].item && d.slots[0].id == bucket, "{item} : seau vide");
                }
                other => panic!("distributeur attendu, obtenu {other:?}"),
            }
            super::super::forget(pos);
            clear_dispenser_level_events();
        }

        // Devant plein : échec de `emptyContents`, seau éjecté (aucun mob).
        clear_dispensed_items();
        let mut world = empty_world(76);
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("cod_bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(world.take_dispenser_spawn_eggs().is_empty());
        assert_eq!(take_dispensed_items().len(), 1, "seau éjecté");
        let sounds = world.take_dispenser_sounds();
        assert!(!sounds.iter().any(|(_, n, _, _)| *n == "item.bucket.empty_fish"));
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispensed_items();
    }

    /// Seau de mob avec `ItemMeta` (`BucketTag` + nom personnalisé) : le
    /// distributeur applique `loadFromBucketTag`, `setFromBucket(true)` et
    /// `appendCustomNameConfig` (variante, PV, âge, cooldown, drapeaux, nom).
    /// Un œuf de spawn renommé transmet aussi son nom.
    #[test]
    fn dispenser_mob_bucket_applique_bucket_tag_et_nom() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let mut world = empty_world(77);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("axolotl_bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let meta = ItemMeta {
            custom_name: Some("Lulu".to_string()),
            bucket_tag: Some(crate::minecraft_data::BucketTag {
                health: Some(7.0),
                age: Some(-100),
                variant: Some(2),
                hunting_cooldown: Some(45),
                no_ai: Some(true),
                silent: Some(true),
                glowing: Some(true),
                invulnerable: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        };
        crate::container::store_block_entity_meta(pos, vec![Some(meta.clone())]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let mobs = world.take_dispenser_spawn_eggs();
        assert_eq!(mobs.len(), 1);
        let mob = &mobs[0];
        assert_eq!(mob.kind, MobKind::Axolotl);
        assert!(mob.from_bucket, "MobBucketItem.spawn → setFromBucket(true)");
        assert_eq!(mob.health, 7.0, "Health du seau");
        assert!(mob.baby, "Age négatif → bébé axolotl");
        assert_eq!(mob.baby_age, 100);
        assert_eq!(mob.variants.axolotl, Some(crate::render::entity::variants::AxolotlVariant::ALL[2]));
        assert_eq!(mob.axolotl.as_ref().unwrap().hunting_cooldown, 45);
        assert!(mob.no_ai && mob.silent && mob.glowing && mob.invulnerable);
        assert_eq!(mob.custom_name.as_deref(), Some("Lulu"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
        clear_dispenser_level_events();

        // Œuf de spawn renommé : le nom du composant est posé sur le mob.
        clear_dispensed_items();
        let mut world = empty_world(78);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("zombie_spawn_egg", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let egg_meta = ItemMeta {
            custom_name: Some("Bobby".to_string()),
            ..Default::default()
        };
        crate::container::store_block_entity_meta(pos, vec![Some(egg_meta)]);
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let mobs = world.take_dispenser_spawn_eggs();
        assert_eq!(mobs.len(), 1);
        assert_eq!(mobs[0].custom_name.as_deref(), Some("Bobby"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
        clear_dispensed_items();
        clear_dispenser_level_events();
    }

    /// Demandes d'armure : chaque `DispenserArmorRequest` porte le son
    /// d'équipement `Equipable.getEquipSound()` (matériau d'armure, élytre,
    /// générique pour bouclier/têtes) et la même demande est mise en file pour
    /// les mobs (`take_dispenser_mob_armor`).
    #[test]
    fn dispenser_mob_armor_queues_request_with_equip_sound() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        clear_dispenser_mob_armor();
        let pos = (2, 300, 2);
        for (item, sound, slot, optional) in [
            ("diamond_helmet", "item.armor.equip_diamond", DispenserEquipSlot::Head, false),
            ("leather_chestplate", "item.armor.equip_leather", DispenserEquipSlot::Chest, false),
            ("elytra", "item.armor.equip_elytra", DispenserEquipSlot::Chest, false),
            ("shield", "item.armor.equip_generic", DispenserEquipSlot::OffHand, false),
            ("creeper_head", "item.armor.equip_generic", DispenserEquipSlot::Head, true),
        ] {
            let mut world = empty_world(77);
            let mut be = DispenserState::new(false);
            be.slots[0] = named_item(item, 1);
            place_dispenser(&mut world, pos, "east", false, be);
            let mut dirty = Vec::new();
            assert!(dispense_from(&mut world, pos, &mut dirty), "{item}");
            let stands = world.take_dispenser_armor();
            let mobs = take_dispenser_mob_armor();
            assert_eq!(stands.len(), 1, "{item}");
            assert_eq!(mobs.len(), 1, "{item} : file mobs");
            assert_eq!(stands[0], mobs[0], "{item} : même demande");
            assert_eq!(stands[0].equip_sound, sound, "{item}");
            assert_eq!(stands[0].equip_slot, slot, "{item}");
            assert_eq!(stands[0].optional, optional, "{item}");
            let sounds = world.take_dispenser_sounds();
            let expected = if optional {
                "block.dispenser.fail"
            } else {
                "block.dispenser.dispense"
            };
            assert!(sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == expected), "{item}");
            super::super::forget(pos);
            clear_dispenser_level_events();
        }
        clear_dispenser_mob_armor();
    }

    /// Poudre d'os en échec (`OptionalDispenseItemBehavior`) : la pile reste
    /// dans le slot (pas d'éjection), son `block.dispenser.fail`, aucune
    /// particule de croissance.
    #[test]
    fn dispenser_bone_meal_failure_keeps_item_and_plays_fail() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let mut world = empty_world(78);
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        world.set_block_world(front.0, front.1, front.2, BLOCK_STONE);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 2);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(take_dispensed_items().is_empty(), "aucune éjection");
        assert!(take_dispenser_particles().is_empty());
        let sounds = world.take_dispenser_sounds();
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        assert!(!sounds.iter().any(|(_, n, _, _)| *n == "item.bone_meal.use"));
        assert!(!sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 2),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        assert!(take_dispenser_level_events()
            .iter()
            .any(|ev| matches!(ev, DispenserLevelEvent::DispenserAnimation { pos: p, .. } if p == &pos)));
        super::super::forget(pos);
    }

    /// Poudre d'os sur `BonemealableBlock` à état : varech (tête → corps +
    /// nouvelle tête d'âge +1), algue marine → algue haute, cornichon de mer
    /// (pickles = 4), `growWaterPlant` (source d'eau → algue) ; son
    /// `item.bone_meal.use` + particules `HappyVillager` + animation 2000.
    #[test]
    fn dispenser_bone_meal_kelp_seagrass_sea_pickle_and_water_plant() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);

        // Varech : kelp (âge 0) avec eau au-dessus → kelp_plant + kelp âge 1.
        let mut world = empty_world(79);
        let kelp = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("kelp").unwrap(),
            &[("age", "0")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, kelp);
        world.set_state_world(front.0, front.1 + 1, front.2, fluid_source_state(FluidKind::Water));
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(front.0, front.1, front.2)
            )),
            "kelp_plant",
            "la tête d'origine devient le corps"
        );
        let above = world.get_state_world(front.0, front.1 + 1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(above)),
            "kelp"
        );
        assert_eq!(crate::world::block::property(above, "age"), Some("1"));
        let sounds = world.take_dispenser_sounds();
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == front && *n == "item.bone_meal.use"));
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        let particles = take_dispenser_particles();
        assert!(!particles.is_empty(), "particules HappyVillager");
        assert!(particles
            .iter()
            .all(|p| p.kind == DispenserParticleKind::HappyVillager));
        assert!(take_dispenser_level_events()
            .iter()
            .any(|ev| matches!(ev, DispenserLevelEvent::DispenserAnimation { .. })));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Algue marine avec eau au-dessus → tall_seagrass bas + haut.
        let mut world = empty_world(80);
        let seagrass = default_state(crate::minecraft_data::id_by_name("seagrass").unwrap());
        world.set_state_world(front.0, front.1, front.2, seagrass);
        world.set_state_world(front.0, front.1 + 1, front.2, fluid_source_state(FluidKind::Water));
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let lower = world.get_state_world(front.0, front.1, front.2);
        let upper = world.get_state_world(front.0, front.1 + 1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(lower)),
            "tall_seagrass"
        );
        assert_eq!(crate::world::block::property(lower, "half"), Some("lower"));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(upper)),
            "tall_seagrass"
        );
        assert_eq!(crate::world::block::property(upper, "half"), Some("upper"));
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Cornichon de mer vivant sur bloc de corail : pickles passe à 4.
        let mut world = empty_world(81);
        let coral = crate::minecraft_data::id_by_name("tube_coral_block").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, coral);
        let pickle = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("sea_pickle").unwrap(),
            &[("pickles", "1"), ("waterlogged", "true")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, pickle);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "pickles"
            ),
            Some("4")
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // `growWaterPlant` : source d'eau sur pierre → algue marine posée.
        let mut world = empty_world(82);
        world.set_block_world(front.0, front.1 - 1, front.2, BLOCK_STONE);
        world.set_state_world(
            front.0,
            front.1,
            front.2,
            fluid_source_state(FluidKind::Water),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let name = crate::minecraft_data::block_name(block_of_state(
            world.get_state_world(front.0, front.1, front.2),
        ));
        assert!(
            matches!(name, "seagrass" | "tall_seagrass"),
            "growWaterPlant pose une algue ({name})"
        );
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == front && *n == "item.bone_meal.use"));
        assert!(!take_dispenser_particles().is_empty());
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();
    }

    /// Poudre d'os sur d'autres `BonemealableBlock` à état : baies sucrées,
    /// cacao, pétales roses, herbe → herbe haute, liane des cavernes
    /// (baies), terre enracinée → racines aériennes, fleur haute (butin).
    #[test]
    fn dispenser_bone_meal_other_state_bonemealables() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);

        // Baies sucrées : âge 1 → 2.
        let mut world = empty_world(83);
        let berry = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("sweet_berry_bush").unwrap(),
            &[("age", "1")],
        )
        .unwrap();
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, dirt);
        world.set_state_world(front.0, front.1, front.2, berry);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "age"
            ),
            Some("2")
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Cacao : âge 0 → 1.
        let mut world = empty_world(84);
        let cocoa = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("cocoa").unwrap(),
            &[("age", "0")],
        )
        .unwrap();
        let jungle_log = crate::minecraft_data::id_by_name("jungle_log").unwrap();
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            world.set_block_world(front.0 + dx, front.1, front.2 + dz, jungle_log);
        }
        world.set_state_world(front.0, front.1, front.2, cocoa);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "age"
            ),
            Some("1")
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Pétales roses : `flower_amount` 2 → 3.
        let mut world = empty_world(85);
        let petals = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("pink_petals").unwrap(),
            &[("flower_amount", "2")],
        )
        .unwrap();
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, dirt);
        world.set_state_world(front.0, front.1, front.2, petals);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "flower_amount"
            ),
            Some("3")
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Herbe (`grass`) sur terre → `tall_grass` bas + haut.
        let mut world = empty_world(86);
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, dirt);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("grass").unwrap(),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let lower = world.get_state_world(front.0, front.1, front.2);
        let upper = world.get_state_world(front.0, front.1 + 1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(lower)),
            "tall_grass"
        );
        assert_eq!(crate::world::block::property(lower, "half"), Some("lower"));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(upper)),
            "tall_grass"
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Liane des cavernes : baies `false` → `true`.
        let mut world = empty_world(87);
        let vines = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("cave_vines").unwrap(),
            &[("berries", "false")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, vines);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::world::block::property(
                world.get_state_world(front.0, front.1, front.2),
                "berries"
            ),
            Some("true")
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Terre enracinée avec air dessous → `hanging_roots` dessous.
        let mut world = empty_world(88);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("rooted_dirt").unwrap(),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(front.0, front.1 - 1, front.2)
            )),
            "hanging_roots"
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();

        // Fleur haute (`sunflower`) : butin d'un item sur place.
        clear_dispensed_items();
        let mut world = empty_world(89);
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, dirt);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("sunflower").unwrap(),
        );
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let items = take_dispensed_items();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].item_id,
            crate::minecraft_data::item_id_u16("sunflower").unwrap()
        );
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();
        clear_dispensed_items();

        // Propagule de palétuvier suspendue : `isBonemealSuccess` vrai sans
        // tirage, `age` 0 → 1.
        let mut world = empty_world(100);
        // Une propagule suspendue exige des feuilles de palétuvier au-dessus
        // (`mangrove_can_survive`), sinon la notification de voisinage la
        // casse dès la pose.
        world.set_block_world(
            front.0,
            front.1 + 1,
            front.2,
            crate::minecraft_data::id_by_name("mangrove_leaves").unwrap(),
        );
        let propagule = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("mangrove_propagule").unwrap(),
            &[("hanging", "true"), ("age", "0")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, propagule);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bone_meal", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let after = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(crate::world::block::property(after, "hanging"), Some("true"));
        assert_eq!(crate::world::block::property(after, "age"), Some("1"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();
    }

    /// Os (`Items.BONE`) : pas de comportement enregistré dans
    /// `DispenseItemBehavior.bootStrap` 1.20.1 (le loup s'apprivoise/soigne
    /// uniquement par `Wolf.mobInteract` manuel) → éjection par défaut.
    #[test]
    fn bone_item_has_no_dispenser_behavior() {
        data();
        assert_eq!(behavior_of(named_item("bone", 1)), Behavior::Default);
    }

    /// Poudreuse : le seau plein joue `item.bucket.empty_powder_snow` (son de
    /// `SolidBucketItem`) + dispense ; le seau vide ramasse la poudreuse
    /// (`PowderSnowBlock.pickupBlock`), émet levelEvent 2001 (`BlockBreak`) et
    /// rend un seau de poudreuse ; l'eau/lave vides jouent leurs sons dédiés ;
    /// l'eau dans le Nether s'évapore (`block.fire.extinguish` + 8 `LargeSmoke`).
    #[test]
    fn dispenser_powder_snow_bucket_sounds_and_empty_bucket_pickups() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let bucket_id = crate::minecraft_data::item_id_u16("bucket").unwrap();

        // Seau de neige poudreuse : son `item.bucket.empty_powder_snow` à la
        // cible + `block.dispenser.dispense` au distributeur.
        let mut world = empty_world(90);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("powder_snow_bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let snow_state = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(snow_state)),
            "powder_snow"
        );
        let sounds = world.take_dispenser_sounds();
        assert!(sounds.iter().any(|(p, n, v, pitch)| *p == front
            && *n == "item.bucket.empty_powder_snow"
            && (*v - 1.0).abs() < 1e-4
            && (*pitch - 1.0).abs() < 1e-4));
        assert!(!sounds.iter().any(|(_, n, _, _)| *n == "block.powder_snow.place"));
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.slots[0].item && d.slots[0].id == bucket_id)
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_level_events();

        // Seau vide sur la poudreuse : air + levelEvent 2001 + seau de poudreuse.
        let mut world = empty_world(91);
        world.set_state_world(front.0, front.1, front.2, snow_state);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::chunk::BLOCK_AIR
        );
        let events = take_dispenser_level_events();
        assert!(
            events.iter().any(|ev| *ev
                == DispenserLevelEvent::BlockBreak {
                    pos: front,
                    state: snow_state
                }),
            "levelEvent 2001 avec l'état de poudreuse ({events:?})"
        );
        let powder_id = crate::minecraft_data::item_id_u16("powder_snow_bucket").unwrap();
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.slots[0].item && d.slots[0].id == powder_id)
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_level_events();

        // Dalle waterloggée : le seau vide retire l'eau sans casser la dalle.
        let mut world = empty_world(92);
        let slab_id = crate::minecraft_data::id_by_name("oak_slab").unwrap();
        let slab = crate::world::block::state_with_over(
            default_state(slab_id),
            &[("waterlogged", "true")],
        )
        .unwrap();
        world.set_state_world(front.0, front.1, front.2, slab);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let after = world.get_state_world(front.0, front.1, front.2);
        assert_eq!(block_of_state(after), slab_id);
        assert_eq!(crate::world::block::property(after, "waterlogged"), Some("false"));
        let water_id = crate::minecraft_data::item_id_u16("water_bucket").unwrap();
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.slots[0].item && d.slots[0].id == water_id)
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_level_events();

        // Seaux d'eau/lave : sons de vidage dédiés à la cible.
        for (item, sound) in [
            ("water_bucket", "item.bucket.empty"),
            ("lava_bucket", "item.bucket.empty_lava"),
        ] {
            let mut world = empty_world(93);
            let mut be = DispenserState::new(false);
            be.slots[0] = named_item(item, 1);
            place_dispenser(&mut world, pos, "east", false, be);
            let mut dirty = Vec::new();
            assert!(dispense_from(&mut world, pos, &mut dirty));
            let sounds = world.take_dispenser_sounds();
            assert!(sounds
                .iter()
                .any(|(p, n, _, _)| *p == front && *n == sound), "{item}");
            assert!(sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
            super::super::forget(pos);
            clear_dispenser_level_events();
        }

        // Eau dans le Nether : évaporation (`block.fire.extinguish` + fumée).
        let mut world = empty_world(94);
        world.dimension = Dimension::Nether;
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("water_bucket", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(
            world.get_block_world(front.0, front.1, front.2),
            crate::world::chunk::BLOCK_AIR,
            "pas d'eau posée dans le Nether"
        );
        let sounds = world.take_dispenser_sounds();
        assert!(sounds.iter().any(|(p, n, v, pitch)| *p == front
            && *n == "block.fire.extinguish"
            && (*v - 0.5).abs() < 1e-4
            && (1.8..=3.4).contains(pitch)));
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        let particles = take_dispenser_particles();
        assert_eq!(particles.len(), 8);
        assert!(particles
            .iter()
            .all(|p| p.kind == DispenserParticleKind::LargeSmoke));
        match super::super::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.slots[0].item && d.slots[0].id == bucket_id)
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        super::super::forget(pos);
        clear_dispenser_particles();
        clear_dispenser_level_events();
    }

    /// Goutteur : l'insertion directe dans un conteneur n'émet ni son 1000 ni
    /// animation 2000 ; l'éjection de repli (aucun conteneur) émet les deux.
    #[test]
    fn dropper_insertion_has_no_sound_or_animation_but_ejection_does() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let mut world = empty_world(95);
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        world.set_block_world(
            front.0,
            front.1,
            front.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        let mut be = DispenserState::new(true);
        be.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        place_dispenser(&mut world, pos, "east", true, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert!(world.take_dispenser_sounds().is_empty(), "insertion muette");
        assert!(take_dispenser_level_events().is_empty());
        match super::super::get(front) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 1),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        super::super::forget(front);

        // Sans conteneur : `DefaultDispenseItemBehavior` → son 1000 + animation.
        clear_dispenser_level_events();
        world.set_block_world(front.0, front.1, front.2, crate::world::chunk::BLOCK_AIR);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        assert_eq!(take_dispensed_items().len(), 1);
        assert!(world
            .take_dispenser_sounds()
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        assert!(take_dispenser_level_events()
            .iter()
            .any(|ev| matches!(ev, DispenserLevelEvent::DispenserAnimation { pos: p, facing: Dir::East } if p == &pos)));
        super::super::forget(pos);
        clear_dispensed_items();
        clear_dispenser_level_events();
    }

    /// Noms personnalisés : l'armor stand et le wagonnet posés copient
    /// `CustomName` de l'item (`EntityType.appendCustomNameConfig` /
    /// `MinecartItem.setCustomName`).
    #[test]
    fn dispenser_copies_custom_names_to_armor_stand_and_minecart() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.custom_name = Some("Sentinelle".to_string());

        let mut world = empty_world(96);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("armor_stand", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        crate::container::store_block_entity_meta(pos, vec![Some(meta.clone())]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let stands = world.take_dispenser_armor_stands();
        assert_eq!(stands.len(), 1);
        assert_eq!(stands[0].custom_name.as_deref(), Some("Sentinelle"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
        clear_dispenser_level_events();

        let mut world = empty_world(97);
        let rail = crate::minecraft_data::id_by_name("rail").unwrap();
        let rail_state = crate::world::block::state_with(
            rail,
            &[("shape", "north_south"), ("powered", "false"), ("waterlogged", "false")],
        )
        .unwrap_or_else(|| default_state(rail));
        world.set_state_world(front.0, front.1, front.2, rail_state);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("chest_minecart", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        meta.custom_name = Some("Wagon".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let carts = world.take_dispenser_minecarts();
        assert_eq!(carts.len(), 1);
        assert_eq!(carts[0].custom_name.as_deref(), Some("Wagon"));
        super::super::clear_item_meta_slot(pos, 0);
        super::super::forget(pos);
        clear_dispenser_level_events();
    }

    /// Nettoyage d'un motif (golem de neige) : chaque cellule non vide émet
    /// `levelEvent 2001` (`BlockBreak` avec son état) et l'animation 2000 est
    /// en file.
    #[test]
    fn dispenser_pattern_cleanup_queues_block_break_level_events() {
        data();
        let _guard = super::super::test_lock();
        clear_dispensed_items();
        clear_dispenser_particles();
        clear_dispenser_level_events();
        let mut world = empty_world(98);
        let pos = (2, 300, 2);
        let front = (3, 300, 2);
        let snow = crate::minecraft_data::id_by_name("snow_block").unwrap();
        world.set_block_world(front.0, front.1 - 1, front.2, snow);
        world.set_block_world(front.0, front.1 - 2, front.2, snow);
        let mut be = DispenserState::new(false);
        be.slots[0] = named_item("carved_pumpkin", 1);
        place_dispenser(&mut world, pos, "east", false, be);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos, &mut dirty));
        let events = take_dispenser_level_events();
        assert!(
            events.iter().any(|ev| matches!(
                ev,
                DispenserLevelEvent::BlockBreak { pos: p, state }
                    if p == &front
                        && crate::minecraft_data::block_name(block_of_state(*state))
                            == "carved_pumpkin"
            )),
            "levelEvent 2001 de la citrouille du motif ({events:?})"
        );
        assert!(
            events.iter().any(|ev| matches!(
                ev,
                DispenserLevelEvent::BlockBreak { state, .. }
                    if crate::minecraft_data::block_name(block_of_state(*state)) == "snow_block"
            )),
            "levelEvent 2001 des blocs de neige"
        );
        assert!(events
            .iter()
            .any(|ev| matches!(ev, DispenserLevelEvent::DispenserAnimation { pos: p, .. } if p == &pos)));
        assert_eq!(world.take_dispenser_pattern_mobs().len(), 1);
        super::super::forget(front);
        super::super::forget(pos);
        clear_dispenser_level_events();
    }

    /// Poudre d'os sur azalée, champignons géants et fungus du Nether : les
    /// features `azalea_tree`, `huge_brown/red_mushroom`, `crimson/warped_fungus`
    /// (`planted=true`) sont posées via le registre worldgen, avec les
    /// validités et probabilités Vanilla (`0.45`, `0.4`).
    #[test]
    fn dispenser_bone_meal_azalea_mushrooms_and_fungi() {
        data();
        let _guard = super::super::test_lock();
        // --- Azalée : validité (fluide au-dessus vide), succès 45 %, arbre ---
        let mut world = empty_world_3x3(101);
        let azalea = state_of("azalea");
        world.set_block_world(8, 299, 8, state_of("dirt"));
        world.set_state_world(8, 300, 8, azalea);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), azalea));
        // Eau au-dessus : cible invalide (`getFluidState(above).isEmpty()`).
        world.set_state_world(
            8,
            301,
            8,
            crate::world::fluid::fluid_source_state(FluidKind::Water),
        );
        assert!(!bonemealable_is_valid(&world, (8, 300, 8), azalea));
        world.set_block_world(8, 301, 8, 0);
        // `isBonemealSuccess` 45 % : on boucle jusqu'au succès.
        let mut rng = 0x1234_ABCDu32;
        let mut grown = false;
        for _ in 0..50 {
            if world.get_block_world(8, 300, 8) != crate::minecraft_data::id_by_name("azalea").unwrap() {
                grown = true;
                break;
            }
            assert!(grow_crop(&mut world, (8, 300, 8), &mut rng, &mut Vec::new()));
        }
        assert!(grown, "l'azalée doit finir par grandir (45 %)");
        assert!(
            count_blocks(&world, &["azalea_leaves", "flowering_azalea_leaves"], 1, 15, 300, 320, 1, 15) > 0,
            "feuillage d'azalée posé"
        );

        // --- Champignon brun : terrain `#mushroom_grow_block` (mycélium,
        // aussi `#dirt`) : en plein ciel, la lumière 15 l'empêcherait de
        // survivre sur terre nue (`MushroomBlock.canSurvive`), mais le
        // mycélium l'autorise toujours. Probabilité 40 % ---
        let mut world = empty_world_3x3(102);
        let brown = state_of("brown_mushroom");
        world.set_block_world(8, 299, 8, state_of("mycelium"));
        world.set_state_world(8, 300, 8, brown);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), brown));
        let mut rng = 0x2222_3333u32;
        let mut grown = false;
        for _ in 0..60 {
            if block_of_state(world.get_state_world(8, 300, 8))
                != crate::minecraft_data::id_by_name("brown_mushroom").unwrap()
            {
                grown = true;
                break;
            }
            assert!(grow_crop(&mut world, (8, 300, 8), &mut rng, &mut Vec::new()));
        }
        assert!(grown, "champignon géant brun posé");
        assert!(
            count_blocks(&world, &["brown_mushroom_block", "mushroom_stem"], 4, 12, 300, 315, 4, 12) > 0
        );

        // --- Champignon rouge (même support mycélium) ---
        let mut world = empty_world_3x3(103);
        let red = state_of("red_mushroom");
        world.set_block_world(8, 299, 8, state_of("mycelium"));
        world.set_state_world(8, 300, 8, red);
        let mut rng = 0x4444_5555u32;
        let mut grown = false;
        for _ in 0..60 {
            if block_of_state(world.get_state_world(8, 300, 8))
                != crate::minecraft_data::id_by_name("red_mushroom").unwrap()
            {
                grown = true;
                break;
            }
            assert!(grow_crop(&mut world, (8, 300, 8), &mut rng, &mut Vec::new()));
        }
        assert!(grown, "champignon géant rouge posé");
        assert!(
            count_blocks(&world, &["red_mushroom_block", "mushroom_stem"], 4, 12, 300, 315, 4, 12) > 0
        );

        // --- Fungus cramoisi : requis `crimson_nylium` dessous ---
        let mut world = empty_world_3x3(104);
        let fungus = state_of("crimson_fungus");
        world.set_block_world(8, 299, 8, state_of("netherrack"));
        world.set_state_world(8, 300, 8, fungus);
        assert!(
            !bonemealable_is_valid(&world, (8, 300, 8), fungus),
            "netherrack ne suffit pas"
        );
        world.set_block_world(8, 299, 8, state_of("crimson_nylium"));
        assert!(bonemealable_is_valid(&world, (8, 300, 8), fungus));
        let mut dirty = Vec::new();
        bonemealable_perform(&mut world, (8, 300, 8), fungus, &mut 0x55AAu32, &mut dirty);
        assert!(
            count_blocks(
                &world,
                &["crimson_stem", "nether_wart_block", "shroomlight", "weeping_vines", "weeping_vines_plant"],
                4, 12, 300, 315, 4, 12
            ) > 0,
            "fungus géant cramoisi posé"
        );
        // Déformé : requis `warped_nylium`.
        let mut world = empty_world_3x3(105);
        let wf = state_of("warped_fungus");
        world.set_block_world(8, 299, 8, state_of("crimson_nylium"));
        world.set_state_world(8, 300, 8, wf);
        assert!(!bonemealable_is_valid(&world, (8, 300, 8), wf));
        world.set_block_world(8, 299, 8, state_of("warped_nylium"));
        assert!(bonemealable_is_valid(&world, (8, 300, 8), wf));
        let mut dirty = Vec::new();
        bonemealable_perform(&mut world, (8, 300, 8), wf, &mut 0x66BBu32, &mut dirty);
        assert!(
            count_blocks(
                &world,
                &["warped_stem", "warped_wart_block", "shroomlight", "twisting_vines", "twisting_vines_plant"],
                4, 12, 300, 315, 4, 12
            ) > 0,
            "fungus géant déformé posé"
        );
    }

    /// Poudre d'os sur `moss_block`, `grass_block` et nyliums : features
    /// dérivées (`moss_patch_bonemeal`, `crimson/warped_forest_vegetation`
    /// bonemeal, `nether_sprouts_bonemeal`, `twisting_vines_bonemeal`) et
    /// boucle de propagation de l'herbe (`GrassBlock.performBonemeal`).
    #[test]
    fn dispenser_bone_meal_moss_grass_and_nylium() {
        data();
        let _guard = super::super::test_lock();
        // --- Moss block : validité air au-dessus ; config dérivée ---
        let mut world = empty_world_3x3(110);
        let moss = state_of("moss_block");
        world.set_block_world(8, 300, 8, moss);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), moss));
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        assert!(!bonemealable_is_valid(&world, (8, 300, 8), moss));
        world.set_block_world(8, 301, 8, 0);
        let derived = moss_patch_bonemeal_feature(&world).expect("moss_patch_bonemeal dérivée");
        match derived {
            ConfiguredFeature::VegetationPatch(cfg) => {
                assert!((cfg.vegetation_chance - 0.6).abs() < 1e-6);
                assert!((cfg.extra_edge_column_chance - 0.75).abs() < 1e-6);
                match cfg.xz_radius {
                    IntProvider::Uniform { min, max } => {
                        assert_eq!((min, max), (1, 2));
                    }
                    other => panic!("xz_radius Uniform attendu, obtenu {other:?}"),
                }
            }
            other => panic!("vegetation_patch attendu, obtenu {other:?}"),
        }
        // Pose réelle sur un sol de pierre (remplaçable `moss_replaceable`).
        let mut changed_for_seed = None;
        for mut seed in 1..=64u32 {
            let mut world = empty_world_3x3(111);
            for x in 5..=11 {
                for z in 5..=11 {
                    world.set_block_world(x, 299, z, BLOCK_STONE);
                }
            }
            world.set_block_world(8, 300, 8, state_of("moss_block"));
            let mut dirty = Vec::new();
            bonemealable_perform(
                &mut world,
                (8, 300, 8),
                state_of("moss_block"),
                &mut seed,
                &mut dirty,
            );
            let moss_count = count_blocks(&world, &["moss_block"], 5, 11, 298, 300, 5, 11);
            let veg = count_blocks(
                &world,
                &[
                    "moss_carpet",
                    "grass",
                    "tall_grass",
                    "azalea",
                    "flowering_azalea",
                ],
                5,
                11,
                300,
                302,
                5,
                11,
            );
            if moss_count > 1 && veg > 0 {
                changed_for_seed = Some(seed);
                break;
            }
        }
        assert!(changed_for_seed.is_some(), "moss_patch_bonemeal étend la mousse et pose de la végétation");

        // --- Grass block : herbe haute / fleur ---
        let mut placed = false;
        for mut seed in 1..=32u32 {
            let mut world = empty_world_3x3(112);
            let grass_block = state_of("grass_block");
            world.set_block_world(8, 299, 8, grass_block);
            let mut dirty = Vec::new();
            bonemealable_perform(&mut world, (8, 299, 8), grass_block, &mut seed, &mut dirty);
            let name = crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(8, 300, 8),
            ));
            let ok = matches!(
                name,
                "grass"
                    | "tall_grass"
                    | "dandelion"
                    | "poppy"
                    | "blue_orchid"
                    | "allium"
                    | "azure_bluet"
                    | "red_tulip"
                    | "orange_tulip"
                    | "white_tulip"
                    | "pink_tulip"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "torchflower"
            );
            if ok {
                placed = true;
                break;
            }
        }
        assert!(placed, "grass_block : plante posée au-dessus (herbe ou fleur du biome)");

        // --- Nylium cramoisi : végétation cramoisie ---
        let mut world = empty_world_3x3(113);
        for x in 5..=11 {
            for z in 5..=11 {
                world.set_block_world(x, 299, z, state_of("crimson_nylium"));
            }
        }
        let crimson_nylium = state_of("crimson_nylium");
        assert!(bonemealable_is_valid(&world, (8, 299, 8), crimson_nylium));
        let mut dirty = Vec::new();
        bonemealable_perform(
            &mut world,
            (8, 299, 8),
            crimson_nylium,
            &mut 0x77CCu32,
            &mut dirty,
        );
        let c = count_blocks(
            &world,
            &["crimson_roots", "crimson_fungus", "warped_fungus"],
            5,
            11,
            300,
            302,
            5,
            11,
        );
        assert!(c > 0, "végétation de forêt cramoisie posée ({c})");

        // --- Nylium déformé : plantes déformées + pousses du Nether + lianes ---
        let mut world = empty_world_3x3(114);
        for x in 5..=11 {
            for z in 5..=11 {
                world.set_block_world(x, 299, z, state_of("warped_nylium"));
            }
        }
        let warped_nylium = state_of("warped_nylium");
        assert!(bonemealable_is_valid(&world, (8, 299, 8), warped_nylium));
        let mut dirty = Vec::new();
        bonemealable_perform(
            &mut world,
            (8, 299, 8),
            warped_nylium,
            &mut 0x88DDu32,
            &mut dirty,
        );
        let w = count_blocks(
            &world,
            &[
                "warped_roots",
                "warped_fungus",
                "crimson_roots",
                "crimson_fungus",
                "nether_sprouts",
                "twisting_vines",
                "twisting_vines_plant",
            ],
            5,
            11,
            300,
            305,
            5,
            11,
        );
        assert!(w > 0, "végétation déformée / pousses posées ({w})");
    }

    /// Poudre d'os sur `glow_lichen` (`MultifaceSpreader`), dripleaves
    /// (`SmallDripleafBlock` → `BigDripleaf.placeWithRandomHeight`,
    /// `BigDripleafBlock`/`BigDripleafStemBlock`) et `pitcher_crop` (double
    /// plante à âge 0..4).
    #[test]
    fn dispenser_bone_meal_glow_lichen_dripleaf_and_pitcher_crop() {
        data();
        let _guard = super::super::test_lock();
        // --- Glow lichen : support mural plein ouest, propagation sur le mur ---
        let mut world = empty_world(120);
        for x in [7, 8] {
            for y in 299..=301 {
                for z in 7..=9 {
                    world.set_block_world(x, y, z, BLOCK_STONE);
                }
            }
        }
        // Retire le bloc 9,300,8 pour y poser le lichen sur la face ouest du
        // mur x=8 (air à l'est et autour).
        world.set_block_world(9, 300, 8, 0);
        let lichen = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("glow_lichen").unwrap(),
            &[
                ("west", "true"),
                ("east", "false"),
                ("north", "false"),
                ("south", "false"),
                ("up", "false"),
                ("down", "false"),
                ("waterlogged", "false"),
            ],
        )
        .expect("état glow_lichen");
        world.set_state_world(9, 300, 8, lichen);
        assert!(bonemealable_is_valid(&world, (9, 300, 8), lichen));
        let before = count_blocks(&world, &["glow_lichen"], 5, 11, 297, 303, 5, 11);
        let mut spread = false;
        let mut rng = 0x99EEu32;
        for _ in 0..10 {
            let cur = world.get_state_world(9, 300, 8);
            bonemealable_perform(&mut world, (9, 300, 8), lichen, &mut rng, &mut Vec::new());
            let after = count_blocks(&world, &["glow_lichen"], 5, 11, 297, 303, 5, 11);
            let _ = cur;
            if after > before {
                spread = true;
                break;
            }
        }
        assert!(spread, "glow_lichen se propage sur le mur ({} → {})", before,
            count_blocks(&world, &["glow_lichen"], 5, 11, 297, 303, 5, 11));

        // --- Small dripleaf (moitié basse) → big dripleaf ---
        let mut world = empty_world(121);
        world.set_block_world(8, 299, 8, state_of("clay"));
        let small_block = crate::minecraft_data::id_by_name("small_dripleaf").unwrap();
        let lower = crate::world::block::state_with(
            small_block,
            &[("half", "lower"), ("facing", "north"), ("waterlogged", "false")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            small_block,
            &[("half", "upper"), ("facing", "north"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, lower);
        world.set_state_world(8, 301, 8, upper);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), lower));
        bonemealable_perform(&mut world, (8, 300, 8), lower, &mut 0xAA11u32, &mut Vec::new());
        assert!(
            count_blocks(&world, &["big_dripleaf", "big_dripleaf_stem"], 7, 9, 300, 306, 7, 9) > 0,
            "small_dripleaf devient big_dripleaf"
        );

        // --- Big dripleaf → tige + nouvelle feuille au-dessus ---
        let mut world = empty_world(122);
        world.set_block_world(8, 299, 8, state_of("clay"));
        let big_block = crate::minecraft_data::id_by_name("big_dripleaf").unwrap();
        let big = crate::world::block::state_with(
            big_block,
            &[("facing", "east"), ("tilt", "none"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, big);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), big));
        bonemealable_perform(&mut world, (8, 300, 8), big, &mut 0xBB22u32, &mut Vec::new());
        let stem = world.get_state_world(8, 300, 8);
        let leaf = world.get_state_world(8, 301, 8);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(stem)),
            "big_dripleaf_stem"
        );
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(leaf)),
            "big_dripleaf"
        );
        assert_eq!(property(stem, "facing"), Some("east"));
        assert_eq!(property(leaf, "facing"), Some("east"));
        assert_eq!(property(leaf, "waterlogged"), Some("false"));
        // Tige : la pousse au-dessus grandit depuis la tête.
        let stem_block = crate::minecraft_data::id_by_name("big_dripleaf_stem").unwrap();
        let stem_state = crate::world::block::state_with(
            stem_block,
            &[("facing", "west"), ("waterlogged", "false")],
        )
        .unwrap();
        let mut world = empty_world(123);
        world.set_block_world(8, 299, 8, state_of("clay"));
        world.set_state_world(8, 300, 8, stem_state);
        let big_w = crate::world::block::state_with(
            big_block,
            &[("facing", "west"), ("tilt", "none"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(8, 301, 8, big_w);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), stem_state));
        bonemealable_perform(&mut world, (8, 300, 8), stem_state, &mut 0xCC33u32, &mut Vec::new());
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(world.get_state_world(8, 301, 8))),
            "big_dripleaf_stem"
        );
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(world.get_state_world(8, 302, 8))),
            "big_dripleaf"
        );

        // --- Pitcher crop : âge 0→1→2→3 (+ moitié haute) → 4, cible haute ---
        let mut world = empty_world(124);
        world.set_block_world(8, 299, 8, state_of("farmland"));
        let pitcher = crate::minecraft_data::id_by_name("pitcher_crop").unwrap();
        let lower0 =
            crate::world::block::state_with(pitcher, &[("age", "0"), ("half", "lower")])
                .unwrap();
        world.set_state_world(8, 300, 8, lower0);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), lower0));
        bonemealable_perform(&mut world, (8, 300, 8), lower0, &mut 1u32, &mut Vec::new());
        let a1 = world.get_state_world(8, 300, 8);
        assert_eq!(property(a1, "age"), Some("1"));
        assert_eq!(property(a1, "half"), Some("lower"));
        bonemealable_perform(&mut world, (8, 300, 8), a1, &mut 2u32, &mut Vec::new());
        let a2 = world.get_state_world(8, 300, 8);
        assert_eq!(property(a2, "age"), Some("2"));
        assert!(
            crate::world::block::is_air_state(world.get_state_world(8, 301, 8)),
            "pas de moitié haute avant l'âge 3"
        );
        // Âge 2 : moitié haute bloquée → cible invalide.
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        assert!(!bonemealable_is_valid(&world, (8, 300, 8), a2));
        world.set_block_world(8, 301, 8, 0);
        assert!(bonemealable_is_valid(&world, (8, 300, 8), a2));
        bonemealable_perform(&mut world, (8, 300, 8), a2, &mut 3u32, &mut Vec::new());
        let a3 = world.get_state_world(8, 300, 8);
        let up3 = world.get_state_world(8, 301, 8);
        assert_eq!(property(a3, "age"), Some("3"));
        assert_eq!(property(up3, "half"), Some("upper"));
        assert_eq!(property(up3, "age"), Some("3"));
        // Cible moitié haute : résout la moitié basse et incrémente les deux.
        assert!(bonemealable_is_valid(&world, (8, 301, 8), up3));
        bonemealable_perform(&mut world, (8, 301, 8), up3, &mut 4u32, &mut Vec::new());
        let a4 = world.get_state_world(8, 300, 8);
        let up4 = world.get_state_world(8, 301, 8);
        assert_eq!(property(a4, "age"), Some("4"));
        assert_eq!(property(up4, "age"), Some("4"));
        assert!(
            !bonemealable_is_valid(&world, (8, 300, 8), a4),
            "âge max : plus de poudre d'os"
        );
        assert!(!bonemealable_is_valid(&world, (8, 301, 8), up4));
        // Lumière insuffisante : plafond au-dessus + pas de ciel → invalide.
        let mut world = empty_world(125);
        world.set_block_world(8, 299, 8, state_of("farmland"));
        world.set_state_world(8, 300, 8, lower0);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        // `sufficientLight` : sous un bloc plein la lumière approchée vaut 0.
        assert!(!pitcher_sufficient_light(&world, (8, 300, 8)));
    }

    /// `BoneMealItem.growWaterPlant` : dans un biome
    /// `#produces_corals_from_bonemeal` (`warm_ocean`), les tentatives peuvent
    /// poser un corail (`#underwater_bonemeals`) au lieu de l'algue ; ailleurs
    /// uniquement `seagrass`. Vérifie aussi `canSurvive` des wall fans.
    #[test]
    fn grow_water_plant_places_corals_only_in_warm_ocean() {
        data();
        // `canSurvive` : wall fan orienté contre un support plein.
        let mut world = empty_world(130);
        world.set_block_world(8, 300, 8, BLOCK_STONE);
        let wall_fan = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("tube_coral_wall_fan").unwrap(),
            &[("facing", "west"), ("waterlogged", "true")],
        )
        .unwrap();
        // Support à l'ouest de la position (8,300,7? facing west → support à l'est?):
        // `facing=west` : le support est à `pos.relative(west.getOpposite()=east)`.
        world.set_block_world(9, 300, 8, BLOCK_STONE);
        assert!(underwater_plant_can_survive(&world, (8, 300, 8), wall_fan));
        world.set_block_world(9, 300, 8, 0);
        assert!(!underwater_plant_can_survive(&world, (8, 300, 8), wall_fan));
        // Seagrass : sol plein hors magma.
        let seagrass = state_of("seagrass");
        world.set_block_world(8, 300, 8, 0);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert!(underwater_plant_can_survive(&world, (8, 300, 8), seagrass));
        world.set_block_world(8, 299, 8, state_of("magma_block"));
        assert!(!underwater_plant_can_survive(&world, (8, 300, 8), seagrass));

        // Recherche d'une position `minecraft:warm_ocean` dans le worldgen
        // (graine 42) et d'une position hors tag.
        let seed = 42i64;
        let vanilla_y = 64;
        let find_biome = |target: &str| -> Option<(i32, i32)> {
            let mut r: i32 = 0;
            while r <= 3072 {
                let step = if r == 0 { 1 } else { 256 };
                let mut dz = -r;
                while dz <= r {
                    let mut dx = -r;
                    while dx <= r {
                        if r == 0 || dx.abs() == r || dz.abs() == r {
                            let id = crate::world::gen::worldgen_biome_at(
                                seed,
                                dx,
                                vanilla_y,
                                dz,
                            )?;
                            let key = crate::world::gen::biome::biome(id)
                                .map(|b| b.key)
                                .unwrap_or("");
                            if key == target {
                                return Some((dx, dz));
                            }
                        }
                        dx += step;
                    }
                    dz += step;
                }
                r += 256;
            }
            None
        };
        let (wx, wz) = find_biome("minecraft:warm_ocean").expect("warm_ocean trouvé");
        let (px, pz) = find_biome("minecraft:plains").expect("plains trouvé");
        let run = |world: &mut World, x: i32, z: i32, rng: &mut u32| -> Vec<String> {
            let cx = x.div_euclid(16);
            let cz = z.div_euclid(16);
            world.chunks.insert(
                (cx, cz),
                Arc::new(Mutex::new(Chunk::new(cx, cz))),
            );
            world.set_block_world(x, 299, z, BLOCK_STONE);
            let mut found = Vec::new();
            for _ in 0..300 {
                world.set_state_world(
                    x,
                    300,
                    z,
                    crate::world::fluid::fluid_source_state(FluidKind::Water),
                );
                let mut dirty = Vec::new();
                assert!(grow_water_plant(world, (x, 300, z), rng, &mut dirty));
                let name = crate::minecraft_data::block_name(block_of_state(
                    world.get_state_world(x, 300, z),
                ));
                if name != "water" && !found.contains(&name.to_string()) {
                    found.push(name.to_string());
                }
            }
            found
        };
        let mut warm_world = World::with_seed_i64(seed);
        let mut rng = 0x1010_2020u32;
        let warm = run(&mut warm_world, wx, wz, &mut rng);
        assert!(
            warm.iter().any(|n| n.contains("coral")),
            "warm_ocean pose des coraux ({warm:?})"
        );
        let mut plains_world = World::with_seed_i64(seed);
        let mut rng = 0x3030_4040u32;
        let plains = run(&mut plains_world, px, pz, &mut rng);
        assert!(
            plains.iter().any(|n| n == "seagrass"),
            "hors biome corallien : seagrass ({plains:?})"
        );
        assert!(
            plains.iter().all(|n| !n.contains("coral")),
            "aucun corail hors warm_ocean ({plains:?})"
        );
    }

    /// Goutteur → alambic : faces respectées (`getSlotsForFace`), potion avec
    /// tag `Potion` convertie dans la fiole, refus sans éjection si la face
    /// n'accepte pas l'item.
    #[test]
    fn dropper_insere_dans_l_alambic_selon_la_face() {
        data();
        let _guard = super::super::test_lock();
        use crate::container::brewing::{self, PotionForm, PotionKind, PotionVariant};
        let mut world = empty_world(12);
        let stand = (2, 299, 2);
        let stand_id = crate::minecraft_data::id_by_name("brewing_stand").unwrap();
        world.set_block_world(stand.0, stand.1, stand.2, stand_id);
        brewing::clear_state(stand);

        // Dessus (goutteur au-dessus, facing=down) : ingrédient seul.
        let wart = crate::minecraft_data::item_id_u16("nether_wart").unwrap();
        let mut top = DispenserState::new(true);
        top.slots[0] = ItemStack::new_item(wart, 2);
        let pos_top = (2, 300, 2);
        place_dispenser(&mut world, pos_top, "down", true, top);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos_top, &mut dirty));
        let st = brewing::state_at(stand).expect("alambic");
        assert_eq!(st.ingredient, ItemStack::new_item(wart, 1));
        match super::super::get(pos_top) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("goutteur attendu : {other:?}"),
        }
        super::super::forget(pos_top);

        // Côté (goutteur à l'ouest, facing=east) : l'ingrédient est refusé et
        // reste dans le goutteur (pas d'éjection).
        let pos_side = (1, 299, 2);
        let mut side = DispenserState::new(true);
        side.slots[0] = ItemStack::new_item(wart, 1);
        place_dispenser(&mut world, pos_side, "east", true, side);
        let before_items = take_dispensed_items().len();
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos_side, &mut dirty));
        assert_eq!(take_dispensed_items().len(), before_items, "aucune éjection");
        match super::super::get(pos_side) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].count, 1),
            other => panic!("goutteur attendu : {other:?}"),
        }
        // Côté → potion acceptée dans la fiole avec son tag.
        let potion_id = crate::minecraft_data::item_id_u16("potion").unwrap();
        let mut meta = ItemMeta::default();
        meta.potion = Some("minecraft:strong_swiftness".to_string());
        if let Some(BlockEntity::Dispenser(d)) = super::super::take(pos_side) {
            let mut d = d;
            d.slots[0] = ItemStack::new_item(potion_id, 1);
            super::super::store(pos_side, BlockEntity::Dispenser(d));
        }
        crate::container::store_block_entity_meta(pos_side, vec![Some(meta)]);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos_side, &mut dirty));
        let st = brewing::state_at(stand).unwrap();
        assert_eq!(
            st.bottle(0),
            Some(brewing::BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Strong,
                form: PotionForm::Drink,
            })
        );
        // Côté → carburant.
        let blaze = crate::minecraft_data::item_id_u16("blaze_powder").unwrap();
        if let Some(BlockEntity::Dispenser(d)) = super::super::take(pos_side) {
            let mut d = d;
            d.slots[0] = ItemStack::new_item(blaze, 1);
            super::super::store(pos_side, BlockEntity::Dispenser(d));
        }
        crate::world::block_entity::clear_item_meta_slot(pos_side, 0);
        let mut dirty = Vec::new();
        assert!(dispense_from(&mut world, pos_side, &mut dirty));
        assert_eq!(brewing::state_at(stand).unwrap().fuel, ItemStack::new_item(blaze, 1));
        super::super::forget(pos_side);
        crate::world::block_entity::clear_item_meta(pos_side);
        brewing::clear_state(stand);
    }

}
