// audio/footsteps.rs - Événements sonores jouables (blocs, eau, lave, menus)
//
// Ce module est la table `sounds.json` côté moteur : chaque [`SoundEvent`] est
// résolu en [`SoundSpec`] — nom Vanilla, fichiers `.ogg`, catégorie de volume
// (`SoundSource`), volume/pitch, spatialisation, boucle et synthèse de secours.
//
// Sources Vanilla 1.20.1 :
//   - blocs      : `block.<SoundType>.{break,step,place}` (cf. `sound_type.rs`) ;
//   - eau        : `entity.player.splash` / `entity.player.splash.high_speed`
//                  (`liquid/splash*.ogg`, `liquid/heavy_splash.ogg`),
//                  `entity.player.swim` (`liquid/swim*.ogg`) — catégorie
//                  `PLAYERS` ;
//   - sous l'eau : `ambient.underwater.{enter,exit,loop}` — catégorie
//                  `AMBIENT` (`undethewater_ambience.ogg` bouclé) ;
//   - lave       : `block.lava.{ambient,pop,extinguish}` — `AMBIENT`/`BLOCKS`,
//                  synthèse **étouffée** (fichiers absents) ;
//   - menus      : `ui.button.click` (`random/click_stereo.ogg`) — catégorie
//                  `MASTER`, **non spatialisé** (`SimpleSoundInstance.forUI`
//                  utilise `Attenuation.NONE`).
use crate::audio::sound_type::{self, BlockAction, SoundType};
use crate::audio::synth::{Action, Material, Synth};
use crate::audio::SoundCategory;
use std::fmt;

/// Nom Vanilla d'un événement sonore (`block.stone.break`, `entity.player.splash`).
///
/// Stocké en deux parties `'static` (le moteur n'alloue pas de `String` par
/// son joué) : le groupe (`block.stone`) et l'action (`break`, vide pour les
/// événements hors blocs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundName(pub &'static str, pub &'static str);

impl SoundName {
    /// Groupe de l'événement (`block.stone`).
    pub fn group(self) -> &'static str {
        self.0
    }

    /// Action de l'événement (`break`, `step`, `place`, `hit`…).
    pub fn action(self) -> &'static str {
        self.1
    }
}

impl fmt::Display for SoundName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.1.is_empty() {
            f.write_str(self.0)
        } else {
            write!(f, "{}.{}", self.0, self.1)
        }
    }
}

/// Fluide d'un bloc (pour les sons d'eau/lave).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Water,
    Lava,
}

/// Fluide d'un bloc (`water`, `lava`) — `None` sinon.
pub fn fluid(id: u16) -> Option<Fluid> {
    match crate::minecraft_data::block_name(id) {
        "water" => Some(Fluid::Water),
        "lava" => Some(Fluid::Lava),
        _ => None,
    }
}

/// Nom court du disque (`music_disc_<x>` → `<x>`) pour `music_disc.<x>` ;
/// `None` si l'item n'est pas un disque (`RecordItem`).
pub fn jukebox_disc_key(item_name: &str) -> Option<&'static str> {
    Some(match item_name {
        "music_disc_11" => "11",
        "music_disc_13" => "13",
        "music_disc_5" => "5",
        "music_disc_blocks" => "blocks",
        "music_disc_cat" => "cat",
        "music_disc_chirp" => "chirp",
        "music_disc_far" => "far",
        "music_disc_mall" => "mall",
        "music_disc_mellohi" => "mellohi",
        "music_disc_otherside" => "otherside",
        "music_disc_pigstep" => "pigstep",
        "music_disc_relic" => "relic",
        "music_disc_stal" => "stal",
        "music_disc_strad" => "strad",
        "music_disc_wait" => "wait",
        "music_disc_ward" => "ward",
        _ => return None,
    })
}

/// Un son jouable par le moteur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundEvent {
    /// Son d'un bloc (`SoundType` + action) : casse, coup, pas, pose.
    Block(SoundType, BlockAction),
    /// Bloc de note : instrument Vanilla (`NoteBlockInstrument`) + note 0..24.
    NoteBlockInstrument { instrument: &'static str, note: u8 },
    /// Cloche frappée (`block.bell.use`, volume 2.0).
    BellUse,
    /// Disque de jukebox (`music_disc.<disc>`, piste `records/<disc>`).
    JukeboxDisc(&'static str),
    /// Éclaboussure en entrant dans l'eau (`entity.player.splash`).
    Splash,
    /// Éclaboussure du bouchon de pêche (`entity.fishing_bobber.splash`,
    /// jouée quand le poisson mord, `FishingHook.catchingFish`).
    FishingBobberSplash,
    /// Lancer de la ligne (`entity.fishing_bobber.throw`).
    FishingBobberThrow,
    /// Remontée de la ligne (`entity.fishing_bobber.retrieve`).
    FishingBobberRetrieve,
    /// Éclaboussure à grande vitesse (`entity.player.splash.high_speed`).
    HeavySplash,
    /// Nage (`entity.player.swim`) — joué à répétition pendant la nage.
    Swim,
    /// Entrée sous l'eau (`ambient.underwater.enter`).
    UnderwaterEnter,
    /// Sortie de l'eau (`ambient.underwater.exit`).
    UnderwaterExit,
    /// Ambiance sous l'eau (`ambient.underwater.loop`) — bouclée.
    UnderwaterLoop,
    /// Ambiance d'eau (`block.water.ambient`) — bouclée.
    WaterAmbient,
    /// Ambiance de lave (`block.lava.ambient`) — bouclée, étouffée.
    LavaAmbient,
    /// Pop de lave (`block.lava.pop`).
    LavaPop,
    /// Lave qui s'éteint (`block.lava.extinguish` → `random/fizz`).
    LavaExtinguish,
    /// Clic des menus (`ui.button.click`, non spatialisé).
    UiClick,
    /// Alias de [`SoundEvent::UiClick`] pour expliciter les boutons de menu
    /// (`ui.button.click`, mêmes fichiers).
    UiButtonClick,
    /// Entrée d'un toast (`ui.toast.in`, volume d'entrée 0.4).
    UiToastIn,
    /// Toast de défi accompli (`ui.toast.challenge_complete`, volume 0.6).
    UiToastChallengeComplete,
    /// Sélection d'un motif au métier à tisser (`ui.loom.select_pattern`).
    UiLoomSelectPattern,
    /// Sélection d'une recette au tailleur de pierre
    /// (`ui.stonecutter.select_recipe`).
    UiStonecutterSelectRecipe,
    /// Tourne-page du livre de recettes (`item.book.page_turn`).
    BookPageTurn,
    /// Pose d'un livre sur un bureau de lecture (`item.book.put`,
    /// `LecternBlock.placeBook` → `playSound(..., BLOCKS, 1.0, 1.0)`).
    BookPut,
    /// Tourne-page d'un bureau de lecture (`item.book.page_turn`,
    /// `levelEvent(1043)` → `playLocalSound(..., BLOCKS, 1.0, rand×0.1+0.9)` ;
    /// volume d'entrée `sounds.json` 2.0).
    LecternPageTurn,

    // ── Météo ────────────────────────────────────────────────────────────────
    /// Pluie (`weather.rain`) — gouttes jouées à la cadence `rainSoundTime`
    /// (`LevelRenderer.tickRain`), pas une boucle.
    WeatherRain,
    /// Tonnerre (`weather.thunder`), joué à chaque éclair.
    WeatherThunder,
    /// Impact d'éclair (`entity.lightning_bolt.impact`, `random/explode*`),
    /// volume 2.0 (Vanilla `LightningBolt.tick`).
    LightningImpact,

    // ── Portails ────────────────────────────────────────────────────────────
    /// Allumage d'un portail (`block.portal.trigger`).
    PortalTrigger,
    /// Traversée d'un portail (`block.portal.travel`).
    PortalTravel,
    /// Ambiance de portail (`block.portal.ambient`) — bouclée.
    PortalAmbient,

    // ── Blocs et interactions ────────────────────────────────────────────────
    /// Ouverture de coffre (`block.chest.open`).
    ChestOpen,
    /// Fermeture de coffre (`block.chest.close`).
    ChestClose,
    /// Ouverture de coffre de l'End (`block.ender_chest.open`).
    EnderChestOpen,
    /// Fermeture de coffre de l'End (`block.ender_chest.close`).
    EnderChestClose,
    /// Ouverture de boîte de shulker (`block.shulker_box.open`).
    ShulkerBoxOpen,
    /// Fermeture de boîte de shulker (`block.shulker_box.close`).
    ShulkerBoxClose,
    /// Utilisation d'une table d'enchantement (`block.enchantment_table.use`).
    EnchantmentTableUse,
    /// Utilisation d'une enclume (`block.anvil.use`, `levelEvent 1030`).
    AnvilUse,
    /// Destruction d'une enclume (`block.anvil.destroy`, `levelEvent 1029`).
    AnvilDestroy,
    /// Atterrissage d'une enclume (`block.anvil.land`, `levelEvent 1031`).
    AnvilLand,
    /// Retrait du résultat d'un métier à tisser (`ui.loom.take_result`).
    UiLoomTakeResult,
    /// Retrait du résultat d'un tailleur de pierre
    /// (`ui.stonecutter.take_result`).
    UiStonecutterTakeResult,
    /// Retrait du résultat d'une table de cartographie
    /// (`ui.cartography_table.take_result`).
    UiCartographyTableTakeResult,
    /// Ouverture de porte en bois (`block.wooden_door.open`).
    WoodenDoorOpen,
    /// Fermeture de porte en bois (`block.wooden_door.close`).
    WoodenDoorClose,
    /// Ouverture de porte en fer (`block.iron_door.open`).
    IronDoorOpen,
    /// Fermeture de porte en fer (`block.iron_door.close`).
    IronDoorClose,
    /// Ouverture de trappe en bois (`block.wooden_trapdoor.open`).
    WoodenTrapdoorOpen,
    /// Fermeture de trappe en bois (`block.wooden_trapdoor.close`).
    WoodenTrapdoorClose,
    /// Ouverture de trappe en fer (`block.iron_trapdoor.open`).
    IronTrapdoorOpen,
    /// Fermeture de trappe en fer (`block.iron_trapdoor.close`).
    IronTrapdoorClose,
    /// Ouverture d'un portillon (`block.fence_gate.open`).
    FenceGateOpen,
    /// Fermeture d'un portillon (`block.fence_gate.close`).
    FenceGateClose,
    /// Clic d'un bouton en bois (`block.wooden_button.click_on`).
    ButtonClick,
    /// Clic d'un bouton en pierre (`block.stone_button.click_on`).
    ButtonClickStone,
    /// Clic d'un levier (`block.lever.click`) — pitch 0,6 (alimenté).
    LeverClick,
    /// Clic d'un levier qui repasse hors tension (pitch 0,5).
    LeverClickOff,
    /// Ouverture de tonneau (`block.barrel.open`).
    BarrelOpen,
    /// Fermeture de tonneau (`block.barrel.close`).
    BarrelClose,
    /// Extension de piston (`block.piston.extend`).
    PistonExtend,
    /// Rétraction de piston (`block.piston.retract`).
    PistonRetract,
    /// Note block (`block.note_block.*`, instrument choisi par le câblage).
    NoteBlock,
    /// Lecture d'un disque (`block.jukebox.play`, piste choisie au câblage).
    JukeboxPlay,
    /// Crépitement de feu de camp (`block.campfire.crackle`).
    CampfireCrackle,
    /// Crépitement du fourneau allumé (`block.furnace.fire_crackle`).
    FurnaceFireCrackle,
    /// Crépitement du haut-fourneau allumé (`block.blastfurnace.fire_crackle`).
    BlastFurnaceFireCrackle,
    /// Fumée du fumoir allumé (`block.smoker.smoke`).
    SmokerSmoke,
    /// Ambiance de feu (`block.fire.ambient`, `fire/fire`).
    FireAmbient,
    /// Ambiance de bougie (`block.candle.ambient`, `block/candle/ambient*`).
    CandleAmbient,
    /// Bougie éteinte (`block.candle.extinguish`,
    /// `block/candle/extinguish*`).
    CandleExtinguish,
    /// Goutte de dripstone qui tombe dans l'eau
    /// (`block.pointed_dripstone.drip_water`, `DripstoneFallAndLandParticle`).
    PointedDripstoneDripWater,
    /// Goutte de dripstone de lave qui tombe
    /// (`block.pointed_dripstone.drip_lava`).
    PointedDripstoneDripLava,
    /// Atterrissage d'une stalactite qui se brise
    /// (`block.pointed_dripstone.land`, `levelEvent 1045`).
    PointedDripstoneLand,
    /// Goutte de lave dans un chaudron
    /// (`block.pointed_dripstone.drip_lava_into_cauldron`, `levelEvent 1046`).
    PointedDripstoneDripLavaIntoCauldron,
    /// Goutte d'eau dans un chaudron
    /// (`block.pointed_dripstone.drip_water_into_cauldron`, `levelEvent 1047`).
    PointedDripstoneDripWaterIntoCauldron,
    /// Goutte de miel qui tombe (`block.beehive.drip`,
    /// `HoneyFallAndLandParticle`).
    BeehiveDrip,
    /// Impact de projectile sur l'améthyste (`block.amethyst_block.hit`).
    AmethystBlockHit,
    /// Tintement d'améthyste (`block.amethyst_block.chime`,
    /// `block/amethyst/shimmer`, volume d'entrée 0.2).
    AmethystBlockChime,
    /// Grande dripleaf qui bascule (`block.big_dripleaf.tilt_down`).
    BigDripleafTiltDown,
    /// Grande dripleaf qui se redresse (`block.big_dripleaf.tilt_up`).
    BigDripleafTiltUp,
    /// Tonnerre de trident (`item.trident.thunder`, volume d'appel 5.0).
    TridentThunder,
    /// Conduit activé (`block.conduit.activate`).
    ConduitActivate,
    /// Conduit désactivé (`block.conduit.deactivate`).
    ConduitDeactivate,
    /// Ambiance de conduit (`block.conduit.ambient`).
    ConduitAmbient,
    /// Courte ambiance de conduit (`block.conduit.ambient.short`).
    ConduitAmbientShort,
    /// Conduit qui attaque (`block.conduit.attack.target`).
    ConduitAttack,
    /// Capteur sculk qui s'active (`block.sculk_sensor.clicking`).
    SculkSensorClicking,
    /// Capteur sculk qui sort du refroidissement
    /// (`block.sculk_sensor.clicking_stop`).
    SculkSensorClickingStop,
    /// Charge sculk (`block.sculk.charge`, `LevelRenderer` événement 3006).
    SculkBlockCharge,
    /// Livre inséré dans une bibliothèque sculptée
    /// (`block.chiseled_bookshelf.insert`).
    ChiseledBookshelfInsert,
    /// Livre enchanté inséré (`block.chiseled_bookshelf.insert_enchanted`).
    ChiseledBookshelfInsertEnchanted,
    /// Livre retiré (`block.chiseled_bookshelf.pickup`).
    ChiseledBookshelfPickup,
    /// Livre enchanté retiré (`block.chiseled_bookshelf.pickup_enchanted`).
    ChiseledBookshelfPickupEnchanted,
    /// Pot décoré brisé par un outil (`block.decorated_pot.shatter`,
    /// `SoundType.DECORATED_POT_CRACKED`).
    DecoratedPotShatter,
    /// Pinceau sur un bloc non suspect (`item.brush.brushing.generic`,
    /// entrée `sounds.json` volume 0.4 / pitch 0.8).
    BrushGeneric,
    /// Pinceau sur `suspicious_sand` (`item.brush.brushing.sand`, volume 0.6 /
    /// pitch 0.6).
    BrushSand,
    /// Pinceau sur `suspicious_gravel` (`item.brush.brushing.gravel`, volume
    /// 0.6 / pitch 0.6).
    BrushGravel,
    /// Complétion du brossage du sable suspect
    /// (`item.brush.brushing.sand.complete`, `levelEvent 3008` côté client).
    BrushSandComplete,
    /// Complétion du brossage du gravier suspect
    /// (`item.brush.brushing.gravel.complete`).
    BrushGravelComplete,

    // ── Objets ───────────────────────────────────────────────────────────────
    /// Ramassage d'objet (`entity.item.pickup`).
    ItemPickup,
    /// Item inséré dans un cadre (`entity.item_frame.add_item` /
    /// `entity.glow_item_frame.add_item`).
    ItemFrameAddItem,
    /// Item retiré d'un cadre (`entity.item_frame.remove_item`).
    ItemFrameRemoveItem,
    /// Item tourné dans un cadre (`entity.item_frame.rotate_item`).
    ItemFrameRotateItem,
    /// Cadre posé (`entity.item_frame.place`).
    ItemFramePlace,
    /// Cadre cassé (`entity.item_frame.break`).
    ItemFrameBreak,
    /// Tableau posé (`entity.painting.place`).
    PaintingPlace,
    /// Tableau cassé (`entity.painting.break`).
    PaintingBreak,
    /// Équipement d'armure (`item.armor.equip_generic`).
    ItemEquip,
    /// Manger (`entity.generic.eat`).
    ItemEat,
    /// Boire (`entity.generic.drink`).
    ItemDrink,
    /// Totem d'immortalité (`item.totem.use`).
    TotemUse,
    /// Interaction refusée sur un panneau ciré (`block.sign.waxed_interact_fail`).
    WaxedSignInteractFail,
    /// Cirage d'un panneau au miel (`item.honeycomb.wax_on`, `levelEvent 3003`).
    HoneycombWaxOn,
    /// Teinture d'un panneau (`item.dye.use`).
    DyeUse,
    /// Encre lumineuse sur un panneau (`item.glow_ink_sac.use`).
    GlowInkSacUse,
    /// Encre noire sur un panneau (`item.ink_sac.use`).
    InkSacUse,
    /// Coup bloqué par un bouclier (`item.shield.block`, événement 29).
    ShieldBlock,
    /// Bouclier brisé/désactivé (`item.shield.break`, événements 30 et casse).
    ShieldBreak,
    /// Remplissage de seau (`item.bucket.fill`).
    BucketFill,
    /// Vidage de seau (`item.bucket.empty`).
    BucketEmpty,
    /// Remplissage d'une bouteille en verre (`item.bottle.fill`).
    BottleFill,
    /// Vidage d'une bouteille (`item.bottle.empty`).
    BottleEmpty,
    /// Remplissage d'un seau de lave (`item.bucket.fill_lava`).
    BucketFillLava,
    /// Vidage d'un seau de lave (`item.bucket.empty_lava`).
    BucketEmptyLava,
    /// Remplissage d'un seau de neige poudreuse (`item.bucket.fill_powder_snow`).
    BucketFillPowderSnow,
    /// Vidage d'un seau de neige poudreuse (`item.bucket.empty_powder_snow`).
    BucketEmptyPowderSnow,
    /// Composteur : objet ajouté sans montée de niveau (`block.composter.fill`,
    /// volume 0.3 / pitch 0.8 du `sounds.json`).
    ComposterFill,
    /// Composteur : niveau monté (`block.composter.fill_success`).
    ComposterFillSuccess,
    /// Composteur vidé (`block.composter.empty`).
    ComposterEmpty,
    /// Composteur mûr (`block.composter.ready`).
    ComposterReady,
    /// Récolte de baies (`block.sweet_berry_bush.pick_berries`, pitch 0.8..1.2).
    SweetBerryPick,
    /// Récolte de baies lumineuses (`block.cave_vines.pick_berries`, mêmes
    /// fichiers que le buisson à baies, pitch 0.8..1.2).
    CaveVinesPick,
    /// Clic sur un comparateur (`block.comparator.click`, volume 0.3).
    ComparatorClick,
    /// Ancre de réapparition chargée (`block.respawn_anchor.charge`).
    RespawnAnchorCharge,
    /// Point de réapparition fixé sur une ancre (`block.respawn_anchor.set_spawn`).
    RespawnAnchorSetSpawn,
    /// Ambiance d'ancre de réapparition chargée (`block.respawn_anchor.ambient`).
    RespawnAnchorAmbient,
    /// Ambiance montante d'une colonne à bulles (`block.bubble_column.upwards_ambient`).
    BubbleColumnUpwardsAmbient,
    /// Ambiance tourbillonnante d'une colonne à bulles (`block.bubble_column.whirlpool_ambient`).
    BubbleColumnWhirlpoolAmbient,
    /// Cisailles sur une ruche pleine (`block.beehive.shear`).
    BeehiveShear,
    /// Tir à l'arc (`entity.arrow.shoot`).
    BowShoot,
    /// Impact de flèche (`entity.arrow.hit`).
    ArrowHit,

    // ── Entités génériques ───────────────────────────────────────────────────
    /// Joueur blessé (`entity.player.hurt`, `DamageEffects.HURT`).
    PlayerHurt,
    /// Joueur qui se noie (`entity.player.hurt_drown`, `DamageEffects.DROWNING`).
    PlayerHurtDrown,
    /// Joueur gelé (`entity.player.hurt_freeze`, `DamageEffects.FREEZING`).
    PlayerHurtFreeze,
    /// Joueur brûlé (`entity.player.hurt_on_fire`, `DamageEffects.BURNING`).
    PlayerHurtOnFire,
    /// Joueur piqué par un buisson à baies (`entity.player.hurt_sweet_berry_bush`,
    /// `DamageEffects.POKING`).
    PlayerHurtSweetBerryBush,
    /// Riposte d'Épines (`enchant.thorns.hit`, `DamageEffects.THORNS`).
    ThornsHit,
    /// Chute du joueur > 4 dégâts (`entity.player.big_fall`, son `damage/fallbig`).
    PlayerBigFall,
    /// Chute du joueur ≤ 4 dégâts (`entity.player.small_fall`).
    PlayerSmallFall,
    /// Balayage à l'épée (`entity.player.attack.sweep`).
    PlayerAttackSweep,
    /// Coup critique (`entity.player.attack.crit`).
    PlayerAttackCrit,
    /// Coup fort (`entity.player.attack.strong`).
    PlayerAttackStrong,
    /// Coup faible (`entity.player.attack.weak`).
    PlayerAttackWeak,
    /// Recul d'attaque en sprint (`entity.player.attack.knockback`).
    PlayerAttackKnockback,
    /// Attaque sans dégâts (`entity.player.attack.nodamage`).
    PlayerAttackNoDamage,
    /// Montée de niveau (`entity.player.levelup`).
    PlayerLevelUp,
    /// Mort du joueur (`entity.player.death`).
    PlayerDeath,
    /// Rot du joueur (`entity.player.burp`).
    PlayerBurp,
    /// Ramassage d'XP (`entity.experience_orb.pickup`).
    XpPickup,
    /// Blessure d'un mob sans son dédié (`entity.generic.hurt`).
    MobHurt,
    /// Mort d'un mob sans son dédié (`entity.generic.death`).
    MobDeath,
    /// Ambiance d'un mob sans son dédié (`entity.generic.ambient`).
    MobAmbient,
    /// Explosion (`entity.generic.explode`).
    Explosion,

    // ── Ambiances ────────────────────────────────────────────────────────────
    /// Ambiance de grotte (`ambient.cave`) — one-shot via `mood_sound`.
    CaveAmbient,
    /// Alias de [`SoundEvent::UnderwaterLoop`] (`ambient.underwater.loop`).
    UnderwaterAmbient,
    /// Ambiance du Nether (`ambient.nether`) — bouclée.
    NetherAmbient,

    /// Son propre à un mob : `entity.<mob>.<action>` (cf. [`mob_event`]).
    Mob(MobSound),
}

/// Action d'un son de mob (table [`mob_event`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobSoundAction {
    /// Ambiance (idle/say).
    Ambient,
    /// Blessure.
    Hurt,
    /// Mort.
    Death,
    /// Pas.
    Step,
    /// Attaque / cri d'attaque.
    Attack,
}

impl MobSoundAction {
    /// Action du nom Vanilla (`entity.zombie.hurt` → `"hurt"`).
    pub fn action(self) -> &'static str {
        match self {
            MobSoundAction::Ambient => "ambient",
            MobSoundAction::Hurt => "hurt",
            MobSoundAction::Death => "death",
            MobSoundAction::Step => "step",
            MobSoundAction::Attack => "attack",
        }
    }
}

/// Son résolu d'un mob (`entity.<kind>.<action>`), construit par [`mob_event`].
///
/// Les champs sont privés : seule la table [`MOB_PROFILES`] peut créer un son
/// de mob, ce qui garantit qu'un nom/fichier existe toujours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobSound {
    kind: &'static str,
    action: MobSoundAction,
}

impl MobSound {
    /// Nom du mob dans la table (`zombie`, `enderdragon`).
    pub fn kind(self) -> &'static str {
        self.kind
    }

    /// Action jouée.
    pub fn action(self) -> MobSoundAction {
        self.action
    }
}

/// Résolution complète d'un [`SoundEvent`] (équivalent `sounds.json` + code).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundSpec {
    /// Nom Vanilla de l'événement.
    pub name: SoundName,
    /// Fichiers `.ogg` candidats (relatifs à `assets/minecraft/sounds/`, sans
    /// extension) ; vide = aucun fichier Vanilla pour ce type.
    pub files: &'static [&'static str],
    /// Catégorie de volume (`soundCategory_*`).
    pub category: SoundCategory,
    /// Volume d'instance Vanilla (`SoundInstance.getVolume()` = volume d'appel
    /// × `sounds.json`), avant `SoundEngine.calculateVolume` (borne 1.0).
    pub volume: f32,
    /// Pitch d'instance Vanilla (`SoundInstance.getPitch()` = pitch d'appel
    /// × pitch `sounds.json`), avant `SoundEngine.calculatePitch` (0.5..2.0).
    pub pitch: f32,
    /// Plage de volume d'instance `(min, max)` : certains appelants Java
    /// tirent un volume aléatoire (`LivingEntity.triggerItemUseEffects`,
    /// `doWaterSplashEffect`). `(volume, volume)` = pas de variation.
    pub volume_range: (f32, f32),
    /// Plage de pitch d'instance `(min, max)` : variation Vanilla des voix
    /// (`LivingEntity.getVoicePitch` ±0,1), portes/coffres (`rand × 0,1 + 0,9`),
    /// explosion (`(1 ± 0,2) × 0,7`)… `(pitch, pitch)` = pas de variation.
    pub pitch_range: (f32, f32),
    /// `attenuation_distance` de l'entrée `sounds.json` (16 par défaut).
    /// La portée réelle est `max(volume, 1) × attenuation_distance`
    /// (`SoundEngine.play`).
    pub attenuation_distance: f32,
    /// Spatialisé (atténuation + panoramique) ou relatif (UI).
    pub positional: bool,
    /// Son continu à boucler (`ambient.underwater.loop`, ambiances).
    pub looping: bool,
    /// Synthèse de secours quand aucun fichier n'est présent.
    pub synth: Synth,
}

/// Fiche sonore d'un mob : fichiers réels de `assets/minecraft/sounds/mob/`,
/// catégorie et paramètres de lecture. Une liste vide signifie que Vanilla
/// n'a pas de son dédié pour cette action (`mob_event` renvoie alors `None`).
struct MobProfile {
    kind: &'static str,
    aliases: &'static [&'static str],
    category: SoundCategory,
    volume: f32,
    pitch: f32,
    ambient: &'static [&'static str],
    hurt: &'static [&'static str],
    death: &'static [&'static str],
    step: &'static [&'static str],
    attack: &'static [&'static str],
}

impl MobProfile {
    fn files(&self, action: MobSoundAction) -> &'static [&'static str] {
        match action {
            MobSoundAction::Ambient => self.ambient,
            MobSoundAction::Hurt => self.hurt,
            MobSoundAction::Death => self.death,
            MobSoundAction::Step => self.step,
            MobSoundAction::Attack => self.attack,
        }
    }
}

/// Table des mobs courants (fichiers recopiés de `sounds.json` 1.20.1).
///
/// Les alias de Vanilla sont respectés quand le fichier existe : par exemple
/// `entity.cow.death` réutilise `mob/cow/hurt*`, `entity.sheep.hurt` réutilise
/// `mob/sheep/say*`. Les actions sans fichier (pas d'un creeper, attaque d'un
/// villageois…) renvoient `None` côté [`mob_event`].
static MOB_PROFILES: &[MobProfile] = &[
    MobProfile {
        kind: "warden",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 4.0,
        pitch: 1.0,
        // L'ambiance dépend de la colère (`Warden.getAmbientSound`) : le
        // Warden la joue lui-même (`entity::mob::WardenState`). Les entrées
        // restent ici pour compléter la table `sounds.json`.
        ambient: &[
            "mob/warden/ambient_1",
            "mob/warden/ambient_2",
            "mob/warden/ambient_3",
            "mob/warden/ambient_4",
            "mob/warden/ambient_5",
            "mob/warden/ambient_6",
            "mob/warden/ambient_7",
            "mob/warden/ambient_8",
            "mob/warden/ambient_9",
            "mob/warden/ambient_10",
            "mob/warden/ambient_11",
            "mob/warden/ambient_12",
        ],
        hurt: &[
            "mob/warden/hurt_1",
            "mob/warden/hurt_2",
            "mob/warden/hurt_3",
            "mob/warden/hurt_4",
        ],
        death: &["mob/warden/death_1", "mob/warden/death_2"],
        step: &[
            "mob/warden/step_1",
            "mob/warden/step_2",
            "mob/warden/step_3",
            "mob/warden/step_4",
        ],
        attack: &["mob/warden/attack_impact_1", "mob/warden/attack_impact_2"],
    },
    MobProfile {
        // `sounds.json` 1.20.1 : pas d'`entity.iron_golem.ambient` ; les pas
        // sont `entity.iron_golem.step` (`IronGolem.playStepSound`, l. 226-228),
        // les dégâts de fissuration `entity.iron_golem.damage` (joué par
        // `IronGolem.hurt`, hors `MobSoundAction`).
        kind: "iron_golem",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[],
        hurt: &[
            "mob/irongolem/hit1",
            "mob/irongolem/hit2",
            "mob/irongolem/hit3",
            "mob/irongolem/hit4",
        ],
        death: &["mob/irongolem/death"],
        step: &[
            "mob/irongolem/walk1",
            "mob/irongolem/walk2",
            "mob/irongolem/walk3",
            "mob/irongolem/walk4",
        ],
        attack: &["mob/irongolem/throw"],
    },
    MobProfile {
        kind: "zombie",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &["mob/zombie/say1", "mob/zombie/say2", "mob/zombie/say3"],
        hurt: &["mob/zombie/hurt1", "mob/zombie/hurt2"],
        death: &["mob/zombie/death"],
        step: &[
            "mob/zombie/step1",
            "mob/zombie/step2",
            "mob/zombie/step3",
            "mob/zombie/step4",
            "mob/zombie/step5",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "skeleton",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/skeleton/say1",
            "mob/skeleton/say2",
            "mob/skeleton/say3",
        ],
        hurt: &[
            "mob/skeleton/hurt1",
            "mob/skeleton/hurt2",
            "mob/skeleton/hurt3",
            "mob/skeleton/hurt4",
        ],
        death: &["mob/skeleton/death"],
        step: &[
            "mob/skeleton/step1",
            "mob/skeleton/step2",
            "mob/skeleton/step3",
            "mob/skeleton/step4",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "creeper",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/creeper/say1",
            "mob/creeper/say2",
            "mob/creeper/say3",
            "mob/creeper/say4",
        ],
        hurt: &[
            "mob/creeper/say1",
            "mob/creeper/say2",
            "mob/creeper/say3",
            "mob/creeper/say4",
        ],
        death: &["mob/creeper/death"],
        step: &[],
        attack: &[],
    },
    // Phantom.java:173-183 : `PHANTOM_AMBIENT`/`_HURT`/`_DEATH`,
    // `getSoundSource` HOSTILE, volume 1.
    MobProfile {
        kind: "phantom",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/phantom/idle1",
            "mob/phantom/idle2",
            "mob/phantom/idle3",
            "mob/phantom/idle4",
            "mob/phantom/idle5",
        ],
        hurt: &[
            "mob/phantom/hurt1",
            "mob/phantom/hurt2",
            "mob/phantom/hurt3",
        ],
        death: &[
            "mob/phantom/death1",
            "mob/phantom/death2",
            "mob/phantom/death3",
        ],
        step: &[],
        attack: &["mob/phantom/bite1", "mob/phantom/bite2"],
    },
    // Bee.java:558-572 : `getAmbientSound` renvoie `null` en Vanilla (le
    // bourdonnement est `BeeSoundInstance` en boucle) ; la table associe donc
    // les fichiers `loop*` à l'ambiance (documenté).
    MobProfile {
        kind: "bee",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 0.4,
        pitch: 1.0,
        ambient: &[
            "mob/bee/loop1",
            "mob/bee/loop2",
            "mob/bee/loop3",
            "mob/bee/loop4",
            "mob/bee/loop5",
        ],
        hurt: &["mob/bee/hurt1", "mob/bee/hurt2", "mob/bee/hurt3"],
        death: &["mob/bee/death1", "mob/bee/death2"],
        step: &[],
        attack: &["mob/bee/sting"],
    },
    // `Panda` (Panda.java) : ambiance `entity.panda.ambient` (idle/nosebreath/
    // pant), dégâts/mort/ pas `entity.panda.*` ; les ambiances
    // `aggressive_ambient`/`worried_ambient` sont choisies par le mob
    // (`Mob::panda_ambient_sound`, jouées via `play_named`).
    MobProfile {
        kind: "panda",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/panda/idle1",
            "mob/panda/idle2",
            "mob/panda/idle3",
            "mob/panda/idle4",
            "mob/panda/nosebreath1",
            "mob/panda/nosebreath2",
            "mob/panda/nosebreath3",
            "mob/panda/pant1",
            "mob/panda/pant2",
        ],
        hurt: &[
            "mob/panda/hurt1",
            "mob/panda/hurt2",
            "mob/panda/hurt3",
            "mob/panda/hurt4",
            "mob/panda/hurt5",
            "mob/panda/hurt6",
        ],
        death: &[
            "mob/panda/death1",
            "mob/panda/death2",
            "mob/panda/death3",
            "mob/panda/death4",
        ],
        step: &[
            "mob/panda/step1",
            "mob/panda/step2",
            "mob/panda/step3",
            "mob/panda/step4",
            "mob/panda/step5",
        ],
        attack: &["mob/panda/bite1", "mob/panda/bite2", "mob/panda/bite3"],
    },
    MobProfile {
        kind: "cow",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 0.4,
        pitch: 1.0,
        ambient: &[
            "mob/cow/say1",
            "mob/cow/say2",
            "mob/cow/say3",
            "mob/cow/say4",
        ],
        hurt: &["mob/cow/hurt1", "mob/cow/hurt2", "mob/cow/hurt3"],
        // Vanilla aliase la mort sur les sons de blessure.
        death: &["mob/cow/hurt1", "mob/cow/hurt2", "mob/cow/hurt3"],
        step: &[
            "mob/cow/step1",
            "mob/cow/step2",
            "mob/cow/step3",
            "mob/cow/step4",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "pig",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &["mob/pig/say1", "mob/pig/say2", "mob/pig/say3"],
        // Pas de fichiers `hurt` dédiés : Vanilla réutilise les cris.
        hurt: &["mob/pig/say1", "mob/pig/say2", "mob/pig/say3"],
        death: &["mob/pig/death"],
        step: &[
            "mob/pig/step1",
            "mob/pig/step2",
            "mob/pig/step3",
            "mob/pig/step4",
            "mob/pig/step5",
        ],
        attack: &[],
    },
    MobProfile {
        // `Strider.getAmbientSound`/`getHurtSound`/`getDeathSound`/
        // `playStepSound` (Strider.java:325-346) : `entity.strider.ambient`
        // (`idle*`), `hurt`, `death`, `step` (`step*` ; `step_lava*` hors
        // `MobSoundAction`).
        kind: "strider",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/strider/idle1",
            "mob/strider/idle2",
            "mob/strider/idle3",
            "mob/strider/idle4",
            "mob/strider/idle5",
            "mob/strider/idle6",
        ],
        hurt: &[
            "mob/strider/hurt1",
            "mob/strider/hurt2",
            "mob/strider/hurt3",
            "mob/strider/hurt4",
        ],
        death: &[
            "mob/strider/death1",
            "mob/strider/death2",
            "mob/strider/death3",
            "mob/strider/death4",
        ],
        step: &[
            "mob/strider/step1",
            "mob/strider/step2",
            "mob/strider/step3",
            "mob/strider/step4",
            "mob/strider/step5",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "sheep",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &["mob/sheep/say1", "mob/sheep/say2", "mob/sheep/say3"],
        hurt: &["mob/sheep/say1", "mob/sheep/say2", "mob/sheep/say3"],
        death: &["mob/sheep/say1", "mob/sheep/say2", "mob/sheep/say3"],
        step: &[
            "mob/sheep/step1",
            "mob/sheep/step2",
            "mob/sheep/step3",
            "mob/sheep/step4",
            "mob/sheep/step5",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "chicken",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &["mob/chicken/say1", "mob/chicken/say2", "mob/chicken/say3"],
        hurt: &["mob/chicken/hurt1", "mob/chicken/hurt2"],
        // Vanilla aliase la mort sur les sons de blessure.
        death: &["mob/chicken/hurt1", "mob/chicken/hurt2"],
        step: &["mob/chicken/step1", "mob/chicken/step2"],
        attack: &[],
    },
    MobProfile {
        kind: "spider",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/spider/say1",
            "mob/spider/say2",
            "mob/spider/say3",
            "mob/spider/say4",
        ],
        // Pas de fichiers `hurt` dédiés : Vanilla réutilise les cris.
        hurt: &[
            "mob/spider/say1",
            "mob/spider/say2",
            "mob/spider/say3",
            "mob/spider/say4",
        ],
        death: &["mob/spider/death"],
        step: &[
            "mob/spider/step1",
            "mob/spider/step2",
            "mob/spider/step3",
            "mob/spider/step4",
        ],
        attack: &[],
    },
    MobProfile {
        kind: "enderman",
        aliases: &["endermen"],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/endermen/idle1",
            "mob/endermen/idle2",
            "mob/endermen/idle3",
            "mob/endermen/idle4",
            "mob/endermen/idle5",
        ],
        hurt: &[
            "mob/endermen/hit1",
            "mob/endermen/hit2",
            "mob/endermen/hit3",
            "mob/endermen/hit4",
        ],
        death: &["mob/endermen/death"],
        step: &[],
        attack: &[],
    },
    MobProfile {
        // `Piglin.java:391-405` : `entity.piglin.ambient`/`hurt`/`death`/`step`
        // et `entity.piglin.angry` (activité FIGHT, `PiglinAi.java:520-521`).
        kind: "piglin",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/piglin/idle1",
            "mob/piglin/idle2",
            "mob/piglin/idle3",
            "mob/piglin/idle4",
            "mob/piglin/idle5",
        ],
        hurt: &[
            "mob/piglin/hurt1",
            "mob/piglin/hurt2",
            "mob/piglin/hurt3",
        ],
        death: &[
            "mob/piglin/death1",
            "mob/piglin/death2",
            "mob/piglin/death3",
            "mob/piglin/death4",
        ],
        step: &[
            "mob/piglin/step1",
            "mob/piglin/step2",
            "mob/piglin/step3",
            "mob/piglin/step4",
            "mob/piglin/step5",
        ],
        attack: &[
            "mob/piglin/angry1",
            "mob/piglin/angry2",
            "mob/piglin/angry3",
            "mob/piglin/angry4",
        ],
    },
    MobProfile {
        kind: "villager",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/villager/idle1",
            "mob/villager/idle2",
            "mob/villager/idle3",
        ],
        hurt: &[
            "mob/villager/hit1",
            "mob/villager/hit2",
            "mob/villager/hit3",
            "mob/villager/hit4",
        ],
        death: &["mob/villager/death"],
        step: &[],
        attack: &[],
    },
    MobProfile {
        kind: "wolf",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 0.4,
        pitch: 1.0,
        ambient: &["mob/wolf/bark1", "mob/wolf/bark2", "mob/wolf/bark3"],
        hurt: &["mob/wolf/hurt1", "mob/wolf/hurt2", "mob/wolf/hurt3"],
        death: &["mob/wolf/death"],
        step: &[
            "mob/wolf/step1",
            "mob/wolf/step2",
            "mob/wolf/step3",
            "mob/wolf/step4",
            "mob/wolf/step5",
        ],
        attack: &["mob/wolf/growl1", "mob/wolf/growl2", "mob/wolf/growl3"],
    },
    MobProfile {
        kind: "cat",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/cat/meow1",
            "mob/cat/meow2",
            "mob/cat/meow3",
            "mob/cat/meow4",
        ],
        hurt: &["mob/cat/hitt1", "mob/cat/hitt2", "mob/cat/hitt3"],
        // Pas de `death` dédié : repli documenté sur les cris de blessure.
        death: &["mob/cat/hitt1", "mob/cat/hitt2", "mob/cat/hitt3"],
        step: &[],
        attack: &["mob/cat/hiss1", "mob/cat/hiss2", "mob/cat/hiss3"],
    },
    MobProfile {
        kind: "ocelot",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/cat/ocelot/idle1",
            "mob/cat/ocelot/idle2",
            "mob/cat/ocelot/idle3",
            "mob/cat/ocelot/idle4",
        ],
        hurt: &[
            "mob/cat/ocelot/death1",
            "mob/cat/ocelot/death2",
            "mob/cat/ocelot/death3",
        ],
        death: &[
            "mob/cat/ocelot/death1",
            "mob/cat/ocelot/death2",
            "mob/cat/ocelot/death3",
        ],
        step: &[],
        attack: &[],
    },
    MobProfile {
        kind: "horse",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 0.8,
        pitch: 1.0,
        ambient: &["mob/horse/idle1", "mob/horse/idle2", "mob/horse/idle3"],
        hurt: &[
            "mob/horse/hit1",
            "mob/horse/hit2",
            "mob/horse/hit3",
            "mob/horse/hit4",
        ],
        death: &["mob/horse/death"],
        step: &[
            "mob/horse/soft1",
            "mob/horse/soft2",
            "mob/horse/soft3",
            "mob/horse/soft4",
            "mob/horse/soft5",
            "mob/horse/soft6",
        ],
        attack: &["mob/horse/angry1"],
    },
    MobProfile {
        kind: "blaze",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/blaze/breathe1",
            "mob/blaze/breathe2",
            "mob/blaze/breathe3",
            "mob/blaze/breathe4",
        ],
        hurt: &[
            "mob/blaze/hit1",
            "mob/blaze/hit2",
            "mob/blaze/hit3",
            "mob/blaze/hit4",
        ],
        death: &["mob/blaze/death"],
        step: &[],
        attack: &[],
    },
    MobProfile {
        kind: "ghast",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 5.0,
        pitch: 1.0,
        ambient: &[
            "mob/ghast/moan1",
            "mob/ghast/moan2",
            "mob/ghast/moan3",
            "mob/ghast/moan4",
            "mob/ghast/moan5",
            "mob/ghast/moan6",
            "mob/ghast/moan7",
        ],
        hurt: &[
            "mob/ghast/scream1",
            "mob/ghast/scream2",
            "mob/ghast/scream3",
            "mob/ghast/scream4",
            "mob/ghast/scream5",
        ],
        death: &["mob/ghast/death"],
        step: &[],
        attack: &["mob/ghast/fireball4"],
    },
    MobProfile {
        kind: "slime",
        aliases: &[],
        category: SoundCategory::Neutral,
        volume: 0.4,
        pitch: 1.0,
        ambient: &[
            "mob/slime/small1",
            "mob/slime/small2",
            "mob/slime/small3",
            "mob/slime/small4",
            "mob/slime/small5",
        ],
        hurt: &[
            "mob/slime/small1",
            "mob/slime/small2",
            "mob/slime/small3",
            "mob/slime/small4",
            "mob/slime/small5",
        ],
        death: &[
            "mob/slime/small1",
            "mob/slime/small2",
            "mob/slime/small3",
            "mob/slime/small4",
            "mob/slime/small5",
        ],
        step: &[
            "mob/slime/small1",
            "mob/slime/small2",
            "mob/slime/small3",
            "mob/slime/small4",
            "mob/slime/small5",
        ],
        attack: &["mob/slime/attack1", "mob/slime/attack2"],
    },
    MobProfile {
        kind: "wither",
        aliases: &[],
        category: SoundCategory::Hostile,
        volume: 1.0,
        pitch: 1.0,
        ambient: &[
            "mob/wither/idle1",
            "mob/wither/idle2",
            "mob/wither/idle3",
            "mob/wither/idle4",
        ],
        hurt: &[
            "mob/wither/hurt1",
            "mob/wither/hurt2",
            "mob/wither/hurt3",
            "mob/wither/hurt4",
        ],
        death: &["mob/wither/death"],
        step: &[],
        attack: &["mob/wither/shoot"],
    },
    MobProfile {
        kind: "enderdragon",
        aliases: &["ender_dragon", "dragon"],
        category: SoundCategory::Hostile,
        volume: 5.0,
        pitch: 1.0,
        ambient: &[
            "mob/enderdragon/growl1",
            "mob/enderdragon/growl2",
            "mob/enderdragon/growl3",
            "mob/enderdragon/growl4",
        ],
        hurt: &[
            "mob/enderdragon/hit1",
            "mob/enderdragon/hit2",
            "mob/enderdragon/hit3",
            "mob/enderdragon/hit4",
        ],
        death: &["mob/enderdragon/end"],
        step: &[],
        attack: &[
            "mob/enderdragon/wings1",
            "mob/enderdragon/wings2",
            "mob/enderdragon/wings3",
            "mob/enderdragon/wings4",
            "mob/enderdragon/wings5",
            "mob/enderdragon/wings6",
        ],
    },
];

/// Fiche d'un mob par nom (insensible à la casse, alias Vanilla acceptés).
fn mob_profile(kind: &str) -> Option<&'static MobProfile> {
    let kind = kind.trim();
    MOB_PROFILES.iter().find(|p| {
        p.kind.eq_ignore_ascii_case(kind) || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(kind))
    })
}

/// Table mob → événement : `entity.<mob>.<action>` avec les fichiers réels de
/// `assets/minecraft/sounds/mob/…`.
///
/// `None` si le mob est inconnu ou si Vanilla n'a pas de fichier pour cette
/// action (par exemple le pas d'un creeper). Le câblage peut alors retomber sur
/// [`SoundEvent::MobHurt`]/[`SoundEvent::MobDeath`]/[`SoundEvent::MobAmbient`].
pub fn mob_event(kind: &str, action: MobSoundAction) -> Option<SoundEvent> {
    let profile = mob_profile(kind)?;
    if profile.files(action).is_empty() {
        return None;
    }
    Some(SoundEvent::Mob(MobSound {
        kind: profile.kind,
        action,
    }))
}

/// Construit une [`SoundSpec`] à partir de ses champs (sucre pour les
/// événements non-blocs).
fn sound(
    name: SoundName,
    files: &'static [&'static str],
    category: SoundCategory,
    volume: f32,
    pitch: f32,
    positional: bool,
    looping: bool,
    synth: Synth,
) -> SoundSpec {
    SoundSpec {
        name,
        files,
        category,
        volume,
        pitch,
        volume_range: (volume, volume),
        pitch_range: (pitch, pitch),
        attenuation_distance: 16.0,
        positional,
        looping,
        synth,
    }
}

impl SoundSpec {
    /// Fixe la plage de volume d'instance (variation Vanilla de l'appelant).
    pub fn with_volume_range(mut self, min: f32, max: f32) -> Self {
        self.volume_range = (min, max);
        self.volume = (min + max) * 0.5;
        self
    }

    /// Fixe la plage de pitch d'instance (variation Vanilla de l'appelant).
    pub fn with_pitch_range(mut self, min: f32, max: f32) -> Self {
        self.pitch_range = (min, max);
        self.pitch = (min + max) * 0.5;
        self
    }

    /// `attenuation_distance` de l'entrée `sounds.json`.
    pub fn with_attenuation_distance(mut self, distance: f32) -> Self {
        self.attenuation_distance = distance;
        self
    }
}

/// Volume Vanilla d'un pas : `volume × 0.15` (`SoundType` / `Level.playStepSound`).
pub fn step_volume(ty: SoundType) -> f32 {
    ty.volume * 0.15
}

/// Pitch Vanilla d'un pas : `SoundType.pitch`, sans variation moteur.
pub fn step_pitch(ty: SoundType) -> f32 {
    ty.pitch
}

/// Volume Vanilla d'une casse : `(volume + 1) / 2`.
pub fn break_volume(ty: SoundType) -> f32 {
    (ty.volume + 1.0) / 2.0
}

/// Pitch Vanilla d'une casse : `pitch × 0.8`.
pub fn break_pitch(ty: SoundType) -> f32 {
    ty.pitch * 0.8
}

/// Volume Vanilla d'une pose : `(volume + 1) / 2` (comme la casse).
pub fn place_volume(ty: SoundType) -> f32 {
    (ty.volume + 1.0) / 2.0
}

/// Pitch Vanilla d'une pose : `pitch × 0.8` (comme la casse).
pub fn place_pitch(ty: SoundType) -> f32 {
    ty.pitch * 0.8
}

/// Volume Vanilla d'une chute (`LivingEntity.playBlockFallSound` :
/// `soundtype.getVolume() * 0.5F`).
pub fn fall_volume(ty: SoundType) -> f32 {
    ty.volume * 0.5
}

/// Pitch Vanilla d'une chute (`LivingEntity.playBlockFallSound` :
/// `soundtype.getPitch() * 0.75F`).
pub fn fall_pitch(ty: SoundType) -> f32 {
    ty.pitch * 0.75
}

/// Volume Vanilla d'un coup de minage : `(volume + 1) / 8`
/// (`MultiPlayerGameMode.continueDestroyBlock`).
pub fn hit_volume(ty: SoundType) -> f32 {
    (ty.volume + 1.0) / 8.0
}

/// Pitch Vanilla d'un coup de minage : `pitch × 0.5`
/// (`MultiPlayerGameMode.continueDestroyBlock`).
pub fn hit_pitch(ty: SoundType) -> f32 {
    ty.pitch * 0.5
}

/// `Player.getHurtSound(DamageSource)` : `DamageEffects.sound()` de la source
/// (`DamageEffects.java`), joué à la place du son générique de blessure.
pub fn player_hurt_sound(effects: crate::entity::damage_source::DamageEffects) -> SoundEvent {
    use crate::entity::damage_source::DamageEffects;
    match effects {
        DamageEffects::Hurt => SoundEvent::PlayerHurt,
        DamageEffects::Thorns => SoundEvent::ThornsHit,
        DamageEffects::Drowning => SoundEvent::PlayerHurtDrown,
        DamageEffects::Burning => SoundEvent::PlayerHurtOnFire,
        DamageEffects::Poking => SoundEvent::PlayerHurtSweetBerryBush,
        DamageEffects::Freezing => SoundEvent::PlayerHurtFreeze,
    }
}

/// Nom `sounds.json` exact d'une action de bloc.
///
/// Certains `SoundType` Vanilla mélangent plusieurs groupes (`LILY_PAD` :
/// `block.big_dripleaf.*` + `block.lily_pad.place`, `CROP` : `block.crop.break`
/// + `block.grass.*` + `item.crop.plant`…), ce que le champ unique
/// `SoundType.group` ne peut pas représenter. Les cas concernés sont résolus
/// ici, d'après `net.minecraft.world.level.block.SoundType`.
fn block_sound_name(ty: SoundType, action: BlockAction, action_name: &'static str) -> SoundName {
    if action == BlockAction::Fall {
        return SoundName(ty.fall_group(), "fall");
    }
    let step_or_hit = || match action {
        BlockAction::Hit => "hit",
        _ => "step",
    };
    match (ty.name, action) {
        ("lily_pad", BlockAction::Break) => SoundName("block.big_dripleaf", "break"),
        ("lily_pad", BlockAction::Step | BlockAction::Hit) => {
            SoundName("block.big_dripleaf", step_or_hit())
        }
        ("crop", BlockAction::Step | BlockAction::Hit) => SoundName("block.grass", step_or_hit()),
        ("crop", BlockAction::Place) => SoundName("item.crop", "plant"),
        ("sweet_berry_bush", BlockAction::Step | BlockAction::Hit) => {
            SoundName("block.grass", step_or_hit())
        }
        ("nether_wart", BlockAction::Step | BlockAction::Hit) => {
            SoundName("block.stone", step_or_hit())
        }
        ("nether_wart", BlockAction::Place) => SoundName("item.nether_wart", "plant"),
        ("small_amethyst_bud", BlockAction::Step | BlockAction::Hit) => {
            SoundName("block.amethyst_cluster", step_or_hit())
        }
        _ => SoundName(ty.group, action_name),
    }
}

impl SoundEvent {
    /// Événement d'un bloc (`SoundType`) et d'une action.
    pub fn of_type(ty: SoundType, action: BlockAction) -> Self {
        SoundEvent::Block(ty, action)
    }

    /// Événement de l'action d'un **bloc** (id du registre) : résout le
    /// `SoundType` (`sound_type::for_block`).
    pub fn of_block(id: u16, action: BlockAction) -> Self {
        SoundEvent::Block(sound_type::for_block(id), action)
    }

    /// Résolution en [`SoundSpec`].
    pub fn spec(self) -> SoundSpec {
        match self {
            SoundEvent::Block(ty, action) => {
                let (name, action_synth) = match action {
                    BlockAction::Break => ("break", Action::Break),
                    BlockAction::Hit => ("hit", Action::Step),
                    BlockAction::Step => ("step", Action::Step),
                    BlockAction::Place => ("place", Action::Place),
                    BlockAction::Fall => ("fall", Action::Step),
                };
                // `SoundType` ne porte que volume/pitch de base : chaque action
                // applique la formule de l'appelant Vanilla (`LevelRenderer` /
                // `MultiPlayerGameMode` / `Entity.playStepSound` / `BlockItem`).
                let (volume, pitch) = match action {
                    BlockAction::Break => (break_volume(ty), break_pitch(ty)),
                    BlockAction::Hit => (hit_volume(ty), hit_pitch(ty)),
                    BlockAction::Step => (step_volume(ty), step_pitch(ty)),
                    BlockAction::Place => (place_volume(ty), place_pitch(ty)),
                    BlockAction::Fall => (fall_volume(ty), fall_pitch(ty)),
                };
                SoundSpec {
                    name: block_sound_name(ty, action, name),
                    files: ty.files(action),
                    // Les pas du joueur sont `PLAYERS` en Vanilla, la casse et
                    // la pose `BLOCKS` (`Level.playSound(..., SoundSource.…)`).
                    category: match action {
                        BlockAction::Step => SoundCategory::Player,
                        // `MultiPlayerGameMode` joue le coup en `BLOCKS`.
                        BlockAction::Hit => SoundCategory::Blocks,
                        _ => SoundCategory::Blocks,
                    },
                    volume,
                    pitch,
                    volume_range: (volume, volume),
                    pitch_range: (pitch, pitch),
                    attenuation_distance: 16.0,
                    positional: true,
                    looping: false,
                    synth: Synth::block(ty.synth, action_synth),
                }
            }
            SoundEvent::Splash => SoundSpec {
                name: SoundName("entity.player.splash", ""),
                files: &["liquid/splash", "liquid/splash2"],
                category: SoundCategory::Player,
                volume: 1.0,
                pitch: 1.0,
                volume_range: (1.0, 1.0),
                // `Entity.doWaterSplashEffect` : `1.0 + (rand − rand) × 0.4`.
                pitch_range: (0.6, 1.4),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            // `entity.fishing_bobber.splash` : `random/splash`, volume 0.25
            // (`FishingHook.catchingFish`), pitch 1,0 ± 0,4 aléatoire appliqué
            // par l'appelant. `Entity.playSound` → `SoundSource.NEUTRAL`.
            SoundEvent::FishingBobberSplash => SoundSpec {
                name: SoundName("entity.fishing_bobber.splash", ""),
                files: &["random/splash"],
                category: SoundCategory::Neutral,
                volume: 0.25,
                pitch: 1.0,
                volume_range: (0.25, 0.25),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            // `entity.fishing_bobber.throw` : `entity/bobber/castfast`, volume
            // d'appel 0,5 (`FishingRodItem.use`), `SoundSource.NEUTRAL`.
            SoundEvent::FishingBobberThrow => SoundSpec {
                name: SoundName("entity.fishing_bobber.throw", ""),
                files: &["entity/bobber/castfast"],
                category: SoundCategory::Neutral,
                // L'appelant applique le volume 0,5 de `FishingRodItem.use`
                // (`play_at_varied`).
                volume: 1.0,
                pitch: 1.0,
                volume_range: (1.0, 1.0),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            // `entity.fishing_bobber.retrieve` : deux variantes au pitch
            // d'entrée 2,4 (`sounds.json`), volume d'appel 1,0.
            SoundEvent::FishingBobberRetrieve => SoundSpec {
                name: SoundName("entity.fishing_bobber.retrieve", ""),
                files: &["entity/bobber/retrieve1", "entity/bobber/retrieve2"],
                category: SoundCategory::Neutral,
                volume: 1.0,
                pitch: 2.4,
                volume_range: (1.0, 1.0),
                pitch_range: (2.4, 2.4),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            SoundEvent::HeavySplash => SoundSpec {
                name: SoundName("entity.player.splash.high_speed", ""),
                files: &["liquid/heavy_splash"],
                category: SoundCategory::Player,
                volume: 1.0,
                pitch: 1.0,
                volume_range: (1.0, 1.0),
                // `Entity.doWaterSplashEffect` : `1.0 + (rand − rand) × 0.4`.
                pitch_range: (0.6, 1.4),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth {
                    amp: 0.3,
                    ..Synth::block(Material::Water, Action::Splash)
                },
            },
            SoundEvent::Swim => SoundSpec {
                name: SoundName("entity.player.swim", ""),
                files: &[
                    "liquid/swim5",
                    "liquid/swim6",
                    "liquid/swim7",
                    "liquid/swim8",
                    "liquid/swim9",
                    "liquid/swim10",
                    "liquid/swim11",
                    "liquid/swim12",
                    "liquid/swim13",
                    "liquid/swim14",
                    "liquid/swim15",
                    "liquid/swim16",
                    "liquid/swim17",
                    "liquid/swim18",
                ],
                category: SoundCategory::Player,
                // Vanilla : `Entity.playSwimSound()` joue à 0.25.
                volume: 0.25,
                pitch: 1.0,
                volume_range: (0.25, 0.25),
                // `Entity.playSwimSound` : `1.0 + (rand − rand) × 0.4`.
                pitch_range: (0.6, 1.4),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth {
                    amp: 0.12,
                    ..Synth::block(Material::Water, Action::Splash)
                },
            },
            SoundEvent::UnderwaterEnter => SoundSpec {
                name: SoundName("ambient.underwater.enter", ""),
                files: &[
                    "ambient/underwater/enter1",
                    "ambient/underwater/enter2",
                    "ambient/underwater/enter3",
                ],
                category: SoundCategory::Ambient,
                // `sounds.json` : chaque entrée `enter*` porte `volume: 0.8`.
                volume: 0.8,
                pitch: 1.0,
                volume_range: (0.8, 0.8),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            SoundEvent::UnderwaterExit => SoundSpec {
                name: SoundName("ambient.underwater.exit", ""),
                files: &[
                    "ambient/underwater/exit1",
                    "ambient/underwater/exit2",
                    "ambient/underwater/exit3",
                ],
                category: SoundCategory::Ambient,
                // `sounds.json` : chaque entrée `exit*` porte `volume: 0.5`.
                volume: 0.5,
                pitch: 1.0,
                volume_range: (0.5, 0.5),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            SoundEvent::UnderwaterLoop => SoundSpec {
                name: SoundName("ambient.underwater.loop", ""),
                files: &["ambient/underwater/underwater_ambience"],
                category: SoundCategory::Ambient,
                // `sounds.json` : `ambient.underwater.loop` porte `volume: 0.65`.
                volume: 0.65,
                pitch: 1.0,
                volume_range: (0.65, 0.65),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: true,
                synth: Synth::ambient(Material::Water),
            },
            SoundEvent::WaterAmbient => SoundSpec {
                name: SoundName("block.water.ambient", ""),
                files: &["liquid/water"],
                // `WaterFluid.animateTick` : `SoundSource.BLOCKS`.
                category: SoundCategory::Blocks,
                // `WaterFluid.animateTick` : `rand × 0.25 + 0.75` et
                // `rand + 0.5`.
                volume: 0.875,
                pitch: 1.0,
                volume_range: (0.75, 1.0),
                pitch_range: (0.5, 1.5),
                attenuation_distance: 16.0,
                positional: true,
                // Vanilla : joué ponctuellement (`WaterFluid.animateTick`),
                // pas en boucle (seul `ambient.underwater.loop` boucle).
                looping: false,
                synth: Synth::ambient(Material::Water),
            },
            SoundEvent::LavaAmbient => SoundSpec {
                name: SoundName("block.lava.ambient", ""),
                files: &["liquid/lava"],
                // `LavaFluid.animateTick` : `SoundSource.BLOCKS`.
                category: SoundCategory::Blocks,
                // `LavaFluid.animateTick` : `0.2 + rand × 0.2`.
                volume: 0.3,
                pitch: 0.975,
                volume_range: (0.2, 0.4),
                pitch_range: (0.9, 1.05),
                attenuation_distance: 16.0,
                positional: true,
                looping: false, // ponctuel (`LavaFluid.animateTick`)
                // Étouffé : passe-bas très bas (`Material::Lava`).
                synth: Synth::ambient(Material::Lava),
            },
            SoundEvent::LavaPop => SoundSpec {
                name: SoundName("block.lava.pop", ""),
                files: &["liquid/lavapop"],
                category: SoundCategory::Blocks,
                // `LavaFluid.animateTick` : `0.2 + rand × 0.2` et
                // `0.9 + rand × 0.15`.
                volume: 0.3,
                pitch: 0.975,
                volume_range: (0.2, 0.4),
                pitch_range: (0.9, 1.05),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Lava, Action::Break),
            },
            SoundEvent::LavaExtinguish => SoundSpec {
                name: SoundName("block.lava.extinguish", ""),
                files: &["random/fizz"],
                category: SoundCategory::Blocks,
                // `LevelRenderer.handleLevelEvent(1501)` : volume 0.5,
                // pitch `2.6 + (r1 − r2) × 0.8` (borné à 2.0 au mixage).
                volume: 0.5,
                pitch: 2.0,
                volume_range: (0.5, 0.5),
                pitch_range: (1.8, 3.4),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Lava, Action::Splash),
            },
            SoundEvent::UiClick => SoundSpec {
                name: SoundName("ui.button.click", ""),
                files: &["random/click_stereo"],
                // `SimpleSoundInstance.forUI` : `SoundSource.MASTER`, relatif,
                // volume **0.25** par défaut.
                category: SoundCategory::Master,
                volume: 0.25,
                pitch: 1.0,
                volume_range: (0.25, 0.25),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: false,
                looping: false,
                synth: Synth::block(Material::Ui, Action::Ui),
            },
            // Alias : mêmes fichiers/paramètres que `UiClick`.
            SoundEvent::UiButtonClick => SoundEvent::UiClick.spec(),
            // `ToastComponent` : `SimpleSoundInstance.forUI(UI_TOAST_IN, 1.0)`,
            // entrée `sounds.json` volume 0.4 (catégorie MASTER, relatif).
            SoundEvent::UiToastIn => sound(
                SoundName("ui.toast.in", ""),
                &["ui/toast/in"],
                SoundCategory::Master,
                0.4,
                1.0,
                false,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            // `AdvancementToast` défi : `UI_TOAST_CHALLENGE_COMPLETE`,
            // entrée volume 0.6.
            SoundEvent::UiToastChallengeComplete => sound(
                SoundName("ui.toast.challenge_complete", ""),
                &["ui/toast/challenge_complete"],
                SoundCategory::Master,
                0.6,
                1.0,
                false,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            // `LoomScreen.mouseClicked` : `forUI(UI_LOOM_SELECT_PATTERN, 1.0F)`
            // → volume d'instance `0.25` × entrée `1.0`, relatif MASTER.
            SoundEvent::UiLoomSelectPattern => sound(
                SoundName("ui.loom.select_pattern", ""),
                &[
                    "ui/loom/select_pattern1",
                    "ui/loom/select_pattern2",
                    "ui/loom/select_pattern3",
                    "ui/loom/select_pattern4",
                    "ui/loom/select_pattern5",
                ],
                SoundCategory::Master,
                0.25,
                1.0,
                false,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            // `StonecutterScreen.mouseClicked` :
            // `forUI(UI_STONECUTTER_SELECT_RECIPE, 1.0F)` → `0.25`, relatif.
            SoundEvent::UiStonecutterSelectRecipe => sound(
                SoundName("ui.stonecutter.select_recipe", ""),
                &["random/click"],
                SoundCategory::Master,
                0.25,
                1.0,
                false,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            // `PageButton.playDownSound` : `forUI(BOOK_PAGE_TURN, 1.0F)` →
            // volume d'instance `0.25` × entrée `2.0` = `0.5`, relatif MASTER.
            SoundEvent::BookPageTurn => sound(
                SoundName("item.book.page_turn", ""),
                &[
                    "item/book/open_flip1",
                    "item/book/open_flip2",
                    "item/book/open_flip3",
                ],
                SoundCategory::Master,
                0.5,
                1.0,
                false,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            // `LecternBlock.placeBook` : `playSound(null, pos, BOOK_PUT,
            // SoundSource.BLOCKS, 1.0F, 1.0F)` ; `sounds.json` sans multiplicateur
            // de volume → volume 1.0, fichiers `close_put1/2`.
            SoundEvent::BookPut => sound(
                SoundName("item.book.put", ""),
                &["item/book/close_put1", "item/book/close_put2"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            // `LecternBlock.signalPageChange` → `levelEvent(1043)` :
            // `playLocalSound(pos, BOOK_PAGE_TURN, BLOCKS, 1.0F,
            // random × 0.1 + 0.9, false)` ; `sounds.json` porte volume 2.0
            // sur chacune des trois variantes → volume effectif 2.0.
            SoundEvent::LecternPageTurn => sound(
                SoundName("item.book.page_turn", ""),
                &[
                    "item/book/open_flip1",
                    "item/book/open_flip2",
                    "item/book/open_flip3",
                ],
                SoundCategory::Blocks,
                2.0,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Ui),
            )
            .with_pitch_range(0.9, 1.0),

            // ── Météo ────────────────────────────────────────────────────────
            SoundEvent::WeatherRain => sound(
                SoundName("weather.rain", ""),
                &[
                    "ambient/weather/rain1",
                    "ambient/weather/rain2",
                    "ambient/weather/rain3",
                    "ambient/weather/rain4",
                    "ambient/weather/rain5",
                    "ambient/weather/rain6",
                    "ambient/weather/rain7",
                    "ambient/weather/rain8",
                ],
                SoundCategory::Weather,
                // `sounds.json` (défaut 1.0) ; `tickRain` passe 0.2.
                1.0,
                1.0,
                true,
                // `LevelRenderer.tickRain` joue des gouttes ponctuelles
                // (cadence `rainSoundTime`) : ce n'est **pas** une boucle.
                false,
                Synth::ambient(Material::Water),
            ),
            SoundEvent::WeatherThunder => sound(
                // `SoundEvents.LIGHTNING_BOLT_THUNDER`.
                SoundName("entity.lightning_bolt.thunder", ""),
                &[
                    "ambient/weather/thunder1",
                    "ambient/weather/thunder2",
                    "ambient/weather/thunder3",
                ],
                SoundCategory::Weather,
                // `LightningBolt` : volume 10000, pitch `0.8 + rand × 0.2`
                // (le gain est ensuite borné à 1.0).
                10_000.0,
                0.9,
                true,
                false,
                Synth {
                    ms: 1_800,
                    amp: 0.30,
                    ..Synth::block(Material::Lava, Action::Break)
                },
            )
            .with_pitch_range(0.8, 1.0),

            SoundEvent::LightningImpact => sound(
                // `SoundEvents.LIGHTNING_BOLT_IMPACT`.
                SoundName("entity.lightning_bolt.impact", ""),
                &[
                    "random/explode1",
                    "random/explode2",
                    "random/explode3",
                    "random/explode4",
                ],
                SoundCategory::Weather,
                // `LightningBolt` : volume 2.0, pitch `0.5 + rand × 0.2`.
                2.0,
                0.6,
                true,
                false,
                Synth {
                    ms: 500,
                    amp: 0.35,
                    ..Synth::block(Material::Lava, Action::Break)
                },
            )
            .with_pitch_range(0.5, 0.7),

            // ── Portails ────────────────────────────────────────────────────
            SoundEvent::PortalTrigger => sound(
                SoundName("block.portal.trigger", ""),
                &["portal/trigger"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Glass, Action::Place),
            ),
            SoundEvent::PortalTravel => sound(
                SoundName("block.portal.travel", ""),
                &["portal/travel"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Glass, Action::Splash),
            ),
            SoundEvent::PortalAmbient => sound(
                SoundName("block.portal.ambient", ""),
                &["portal/portal"],
                SoundCategory::Blocks,
                // Volume 0.5 et pitch `rand × 0.4 + 0.8` portés par l'événement.
                1.0,
                1.0,
                true,
                true, // ambiance de portail
                Synth::ambient(Material::Glass),
            )
            // `sounds.json` : `attenuation_distance: 10`.
            .with_attenuation_distance(10.0),

            // ── Blocs et interactions ───────────────────────────────────────
            SoundEvent::ChestOpen => sound(
                SoundName("block.chest.open", ""),
                &["block/chest/open"],
                SoundCategory::Blocks,
                // `ChestBlockEntity.playSound` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::ChestClose => sound(
                SoundName("block.chest.close", ""),
                &[
                    "block/chest/close1",
                    "block/chest/close2",
                    "block/chest/close3",
                ],
                SoundCategory::Blocks,
                // `ChestBlockEntity.playSound` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::EnderChestOpen => sound(
                SoundName("block.ender_chest.open", ""),
                &["block/enderchest/open"],
                SoundCategory::Blocks,
                // `EnderChestBlockEntity.onOpen` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::EnderChestClose => sound(
                SoundName("block.ender_chest.close", ""),
                &["block/enderchest/close"],
                SoundCategory::Blocks,
                // `EnderChestBlockEntity.onClose` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Stone, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::ShulkerBoxOpen => sound(
                SoundName("block.shulker_box.open", ""),
                &["block/shulker_box/open"],
                SoundCategory::Blocks,
                // `ShulkerBoxBlockEntity.startOpen` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::ShulkerBoxClose => sound(
                SoundName("block.shulker_box.close", ""),
                &["block/shulker_box/close"],
                SoundCategory::Blocks,
                // `ShulkerBoxBlockEntity.stopOpen` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::EnchantmentTableUse => sound(
                SoundName("block.enchantment_table.use", ""),
                &[
                    "block/enchantment_table/enchant1",
                    "block/enchantment_table/enchant2",
                    "block/enchantment_table/enchant3",
                ],
                SoundCategory::Blocks,
                // `EnchantmentMenu.clicked` : volume 1.0,
                // pitch `rand × 0.1 + 0.9`.
                1.0,
                0.95,
                true,
                false,
                Synth::block(Material::Stone, Action::Ui),
            )
            .with_pitch_range(0.9, 1.0),
            // `LevelRenderer` 1029/1030/1031 : `block.anvil.use` /
            // `destroy` volume 1.0, `land` volume 0.3 ; pitch `rand × 0.1 +
            // 0.9` (sources `sounds.json` : `random/anvil_*`).
            SoundEvent::AnvilUse => sound(
                SoundName("block.anvil.use", ""),
                &["random/anvil_use"],
                SoundCategory::Blocks,
                1.0,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::AnvilDestroy => sound(
                SoundName("block.anvil.destroy", ""),
                &["random/anvil_break"],
                SoundCategory::Blocks,
                1.0,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::AnvilLand => sound(
                SoundName("block.anvil.land", ""),
                &["random/anvil_land"],
                SoundCategory::Blocks,
                0.3,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Step),
            )
            .with_pitch_range(0.9, 1.0),
            // `LoomMenu.onTake` : `level.playSound(..., BLOCKS, 1.0, 1.0)`,
            // entrées `sounds.json` à volume 0.5.
            SoundEvent::UiLoomTakeResult => sound(
                SoundName("ui.loom.take_result", ""),
                &["ui/loom/take_result1", "ui/loom/take_result2"],
                SoundCategory::Blocks,
                0.5,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            // `StonecutterMenu.onTake` : volume 1.0, pitch 1.0 ; les entrées
            // `sounds.json` doublent `cut1`/`cut2` avec un pitch 0.92.
            SoundEvent::UiStonecutterTakeResult => sound(
                SoundName("ui.stonecutter.take_result", ""),
                &["ui/stonecutter/cut1", "ui/stonecutter/cut2"],
                SoundCategory::Blocks,
                1.0,
                0.96,
                true,
                false,
                Synth::block(Material::Stone, Action::Break),
            )
            .with_pitch_range(0.92, 1.0),
            // `CartographyTableMenu.onTake` : volume 1.0, pitch 1.0.
            SoundEvent::UiCartographyTableTakeResult => sound(
                SoundName("ui.cartography_table.take_result", ""),
                &[
                    "ui/cartography_table/drawmap1",
                    "ui/cartography_table/drawmap2",
                    "ui/cartography_table/drawmap3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            SoundEvent::WoodenDoorOpen => sound(
                SoundName("block.wooden_door.open", ""),
                &["block/wooden_door/open1", "block/wooden_door/open2"],
                SoundCategory::Blocks,
                // `DoorBlock.playSound` : volume 1.0 × entrée 0.9,
                // pitch `rand × 0.1 + 0.9`.
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::WoodenDoorClose => sound(
                SoundName("block.wooden_door.close", ""),
                &[
                    "block/wooden_door/close1",
                    "block/wooden_door/close2",
                    "block/wooden_door/close3",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::IronDoorOpen => sound(
                SoundName("block.iron_door.open", ""),
                &[
                    "block/iron_door/open1",
                    "block/iron_door/open2",
                    "block/iron_door/open3",
                    "block/iron_door/open4",
                ],
                SoundCategory::Blocks,
                // `DoorBlock.playSound` : volume 1.0 × entrée 0.9.
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::IronDoorClose => sound(
                SoundName("block.iron_door.close", ""),
                &[
                    "block/iron_door/close1",
                    "block/iron_door/close2",
                    "block/iron_door/close3",
                    "block/iron_door/close4",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            // Trappes : `TrapDoorBlock.playSound` (volume 1.0 × entrée 0.9,
            // pitch `rand × 0.1 + 0.9`). Fichiers `block/{wooden,iron}_trapdoor`.
            SoundEvent::WoodenTrapdoorOpen => sound(
                SoundName("block.wooden_trapdoor.open", ""),
                &[
                    "block/wooden_trapdoor/open1",
                    "block/wooden_trapdoor/open2",
                    "block/wooden_trapdoor/open3",
                    "block/wooden_trapdoor/open4",
                    "block/wooden_trapdoor/open5",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::WoodenTrapdoorClose => sound(
                SoundName("block.wooden_trapdoor.close", ""),
                &[
                    "block/wooden_trapdoor/close1",
                    "block/wooden_trapdoor/close2",
                    "block/wooden_trapdoor/close3",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::IronTrapdoorOpen => sound(
                SoundName("block.iron_trapdoor.open", ""),
                &[
                    "block/iron_trapdoor/open1",
                    "block/iron_trapdoor/open2",
                    "block/iron_trapdoor/open3",
                    "block/iron_trapdoor/open4",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::IronTrapdoorClose => sound(
                SoundName("block.iron_trapdoor.close", ""),
                &[
                    "block/iron_trapdoor/close1",
                    "block/iron_trapdoor/close2",
                    "block/iron_trapdoor/close3",
                    "block/iron_trapdoor/close4",
                ],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Metal, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::FenceGateOpen => sound(
                SoundName("block.fence_gate.open", ""),
                &["block/fence_gate/open1", "block/fence_gate/open2"],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::FenceGateClose => sound(
                SoundName("block.fence_gate.close", ""),
                &["block/fence_gate/close1", "block/fence_gate/close2"],
                SoundCategory::Blocks,
                0.9,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::ButtonClick => sound(
                SoundName("block.wooden_button.click_on", ""),
                // `BlockSetType.WOOD.buttonClickOn` → `random/wood_click`
                // (`ButtonBlock.playSound`, volume d'entrée 0.3, pitch 0.6).
                &["random/wood_click"],
                SoundCategory::Blocks,
                0.3,
                0.6,
                true,
                false,
                Synth::block(Material::Wood, Action::Ui),
            ),
            SoundEvent::ButtonClickStone => sound(
                SoundName("block.stone_button.click_on", ""),
                // `BlockSetType.STONE.buttonClickOn` → `random/click`.
                &["random/click"],
                SoundCategory::Blocks,
                0.3,
                0.6,
                true,
                false,
                Synth::block(Material::Stone, Action::Ui),
            ),
            SoundEvent::LeverClick => sound(
                SoundName("block.lever.click", ""),
                // `LeverBlock.use` : volume 0.3, pitch 0.6 (alimenté).
                &["random/click"],
                SoundCategory::Blocks,
                0.3,
                0.6,
                true,
                false,
                Synth::block(Material::Wood, Action::Ui),
            ),
            SoundEvent::LeverClickOff => sound(
                SoundName("block.lever.click", ""),
                // `LeverBlock.use` : volume 0.3, pitch 0.5 (hors tension).
                &["random/click"],
                SoundCategory::Blocks,
                0.3,
                0.5,
                true,
                false,
                Synth::block(Material::Wood, Action::Ui),
            ),
            SoundEvent::BarrelOpen => sound(
                SoundName("block.barrel.open", ""),
                &["block/barrel/open1", "block/barrel/open2"],
                SoundCategory::Blocks,
                // `BarrelBlockEntity.playSound` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::BarrelClose => sound(
                SoundName("block.barrel.close", ""),
                &["block/barrel/close"],
                SoundCategory::Blocks,
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::PistonExtend => sound(
                SoundName("block.piston.extend", ""),
                // `PistonBaseBlock.tryMove` : volume 0.5,
                // pitch `rand × 0.25 + 0.6`.
                &["tile/piston/out"],
                SoundCategory::Blocks,
                0.5,
                0.725,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            )
            .with_pitch_range(0.6, 0.85),
            SoundEvent::PistonRetract => sound(
                // Nom Vanilla : `block.piston.contract` (`SoundEvents.PISTON_CONTRACT`).
                SoundName("block.piston.contract", ""),
                &["tile/piston/in"],
                SoundCategory::Blocks,
                // `PistonBaseBlock.tryMove` : volume 0.5,
                // pitch `rand × 0.15 + 0.6`.
                0.5,
                0.675,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            )
            .with_pitch_range(0.6, 0.75),
            SoundEvent::NoteBlockInstrument { instrument, note } => {
                let (file, files): (&'static str, &'static [&'static str]) = match instrument {
                    "basedrum" => ("basedrum", &["note/bd"]),
                    "bass" => ("bass", &["note/bassattack"]),
                    "snare" => ("snare", &["note/snare"]),
                    "hat" => ("hat", &["note/hat"]),
                    "bell" => ("bell", &["note/bell"]),
                    "flute" => ("flute", &["note/flute"]),
                    "guitar" => ("guitar", &["note/guitar"]),
                    "chime" => ("chime", &["note/icechime"]),
                    "xylophone" => ("xylophone", &["note/xylobone"]),
                    "iron_xylophone" => ("iron_xylophone", &["note/iron_xylophone"]),
                    "cow_bell" => ("cow_bell", &["note/cow_bell"]),
                    "didgeridoo" => ("didgeridoo", &["note/didgeridoo"]),
                    "bit" => ("bit", &["note/bit"]),
                    "banjo" => ("banjo", &["note/banjo"]),
                    "pling" => ("pling", &["note/pling"]),
                    _ => ("harp", &["note/harp2"]),
                };
                let mut spec = sound(
                    SoundName("block.note_block", file),
                    files,
                    SoundCategory::Records,
                    // `NoteBlock.playNote` : volume 3.0, pitch `2^((note-12)/12)`.
                    3.0,
                    1.0,
                    true,
                    false,
                    Synth::block(Material::Wood, Action::Place),
                );
                let note_pitch = 2.0f32.powf((note.min(24) as f32 - 12.0) / 12.0);
                spec.pitch = note_pitch;
                spec.pitch_range = (note_pitch, note_pitch);
                spec
            }
            SoundEvent::JukeboxDisc(disc) => {
                // `RecordItem.getSound()` : chaque disque a un événement
                // `music_disc.<nom>` (fichier `records/<nom>`).
                let files: &'static [&'static str] = match disc {
                    "11" => &["records/11"],
                    "13" => &["records/13"],
                    "5" => &["records/5"],
                    "blocks" => &["records/blocks"],
                    "cat" => &["records/cat"],
                    "chirp" => &["records/chirp"],
                    "far" => &["records/far"],
                    "mall" => &["records/mall"],
                    "mellohi" => &["records/mellohi"],
                    "otherside" => &["records/otherside"],
                    "pigstep" => &["records/pigstep"],
                    "relic" => &["records/relic"],
                    "stal" => &["records/stal"],
                    "strad" => &["records/strad"],
                    "wait" => &["records/wait"],
                    "ward" => &["records/ward"],
                    _ => &["records/13"],
                };
                sound(
                    SoundName("music_disc", disc),
                    files,
                    SoundCategory::Records,
                    // `SimpleSoundInstance.forRecord` : volume 4.0, pitch 1.0,
                    // atténuation linéaire (portée 64 blocs).
                    4.0,
                    1.0,
                    true,
                    false,
                    Synth::block(Material::Wood, Action::Place),
                )
            }
            SoundEvent::BellUse => sound(
                SoundName("block.bell", "use"),
                &["block/bell/bell_use01", "block/bell/bell_use02"],
                SoundCategory::Blocks,
                // `BellBlock.attemptToRing` : volume d'appel 2.0 × entrée 12.0
                // (portée 384 blocs) ; variantes de pitch 0.93/0.95/0.97.
                24.0,
                0.95,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            )
            .with_pitch_range(0.93, 0.97),
            SoundEvent::NoteBlock => sound(
                // Nom représentatif : le câblage choisit l'instrument
                // (`block.note_block.<instrument>`), tous les fichiers réels
                // sont listés ici en attendant.
                SoundName("block.note_block.harp", ""),
                &[
                    "note/banjo",
                    "note/bassattack",
                    "note/bass",
                    "note/bd",
                    "note/bell",
                    "note/bit",
                    "note/cow_bell",
                    "note/didgeridoo",
                    "note/flute",
                    "note/guitar",
                    "note/harp",
                    "note/harp2",
                    "note/hat",
                    "note/icechime",
                    "note/iron_xylophone",
                    "note/pling",
                    "note/snare",
                    "note/xylobone",
                ],
                SoundCategory::Records,
                // `NoteBlock.playNote` : volume 3.0 (borné à 1.0 au mixage).
                3.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            SoundEvent::JukeboxPlay => sound(
                // Piste choisie au câblage (`music_disc.<disc>`) ; la liste
                // complète évite un silence si l'événement est joué tel quel.
                SoundName("music_disc.13", ""),
                &[
                    "records/11",
                    "records/13",
                    "records/5",
                    "records/blocks",
                    "records/cat",
                    "records/chirp",
                    "records/far",
                    "records/mall",
                    "records/mellohi",
                    "records/otherside",
                    "records/pigstep",
                    "records/relic",
                    "records/stal",
                    "records/strad",
                    "records/wait",
                    "records/ward",
                ],
                SoundCategory::Records,
                1.0,
                1.0,
                true,
                false,
                Synth {
                    ms: 1_000,
                    amp: 0.15,
                    ..Synth::block(Material::Ui, Action::Ambient)
                },
            ),
            SoundEvent::CampfireCrackle => sound(
                SoundName("block.campfire.crackle", ""),
                &[
                    "block/campfire/crackle1",
                    "block/campfire/crackle2",
                    "block/campfire/crackle3",
                    "block/campfire/crackle4",
                    "block/campfire/crackle5",
                    "block/campfire/crackle6",
                ],
                SoundCategory::Blocks,
                // `CampfireBlock.animateTick` : volume `0.5 + rand`,
                // pitch `rand × 0.7 + 0.6` portés par `AmbientSoundEvent`.
                1.0,
                1.0,
                true,
                false, // Vanilla joue des crépitements ponctuels
                Synth::block(Material::Lava, Action::Break),
            ),
            SoundEvent::FurnaceFireCrackle => sound(
                SoundName("block.furnace.fire_crackle", ""),
                &[
                    "block/furnace/fire_crackle1",
                    "block/furnace/fire_crackle2",
                    "block/furnace/fire_crackle3",
                    "block/furnace/fire_crackle4",
                    "block/furnace/fire_crackle5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false, // ponctuel (`FurnaceBlock.animateTick`)
                Synth::block(Material::Lava, Action::Break),
            ),
            SoundEvent::BlastFurnaceFireCrackle => sound(
                SoundName("block.blastfurnace.fire_crackle", ""),
                &[
                    "block/blastfurnace/blastfurnace1",
                    "block/blastfurnace/blastfurnace2",
                    "block/blastfurnace/blastfurnace3",
                    "block/blastfurnace/blastfurnace4",
                    "block/blastfurnace/blastfurnace5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false, // ponctuel (`BlastFurnaceBlock.animateTick`)
                Synth::block(Material::Lava, Action::Break),
            ),
            SoundEvent::SmokerSmoke => sound(
                SoundName("block.smoker.smoke", ""),
                &[
                    "block/smoker/smoker1",
                    "block/smoker/smoker2",
                    "block/smoker/smoker3",
                    "block/smoker/smoker4",
                    "block/smoker/smoker5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false, // ponctuel (`SmokerBlock.animateTick`)
                Synth::block(Material::Lava, Action::Ambient),
            ),
            SoundEvent::FireAmbient => sound(
                SoundName("block.fire.ambient", ""),
                &["fire/fire"],
                SoundCategory::Blocks,
                // `BaseFireBlock.animateTick` : `1.0 + rand` et
                // `rand × 0.7 + 0.3` portés par `AmbientSoundEvent`.
                1.0,
                1.0,
                true,
                false, // ponctuel (`animateTick`)
                Synth::block(Material::Lava, Action::Ambient),
            ),
            SoundEvent::ConduitActivate => sound(
                SoundName("block.conduit", "activate"),
                &["block/conduit/activate"],
                SoundCategory::Blocks,
                // `sounds.json` : volume 0.9.
                0.9,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            SoundEvent::ConduitDeactivate => sound(
                SoundName("block.conduit", "deactivate"),
                &["block/conduit/deactivate"],
                SoundCategory::Blocks,
                // `sounds.json` : volume 0.7.
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            SoundEvent::ConduitAmbient => sound(
                SoundName("block.conduit", "ambient"),
                &["block/conduit/ambient"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Ambient),
            ),
            SoundEvent::ConduitAmbientShort => sound(
                SoundName("block.conduit", "ambient.short"),
                &[
                    "block/conduit/short1",
                    "block/conduit/short2",
                    "block/conduit/short3",
                    "block/conduit/short4",
                    "block/conduit/short5",
                    "block/conduit/short6",
                    "block/conduit/short7",
                    "block/conduit/short8",
                    "block/conduit/short9",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Ambient),
            ),
            SoundEvent::ConduitAttack => sound(
                SoundName("block.conduit", "attack.target"),
                &[
                    "block/conduit/attack1",
                    "block/conduit/attack2",
                    "block/conduit/attack3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Break),
            ),
            SoundEvent::SculkBlockCharge => sound(
                SoundName("block.sculk", "charge"),
                &[
                    "block/sculk/charge1",
                    "block/sculk/charge2",
                    "block/sculk/charge3",
                    "block/sculk/charge4",
                    "block/sculk/charge5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Ambient),
            ),
            SoundEvent::SculkSensorClicking => sound(
                SoundName("block.sculk_sensor", "clicking"),
                &[
                    "block/sculk_sensor/sculk_clicking1",
                    "block/sculk_sensor/sculk_clicking2",
                    "block/sculk_sensor/sculk_clicking3",
                    "block/sculk_sensor/sculk_clicking4",
                    "block/sculk_sensor/sculk_clicking5",
                    "block/sculk_sensor/sculk_clicking6",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            SoundEvent::SculkSensorClickingStop => sound(
                SoundName("block.sculk_sensor", "clicking_stop"),
                &[
                    "block/sculk_sensor/sculk_clicking_stop1",
                    "block/sculk_sensor/sculk_clicking_stop2",
                    "block/sculk_sensor/sculk_clicking_stop3",
                    "block/sculk_sensor/sculk_clicking_stop4",
                    "block/sculk_sensor/sculk_clicking_stop5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            // `ChiseledBookShelfBlock.addBook` / `removeBook` : sons dédiés,
            // `sounds.json` à volume 0.8 par entrée (variantes de pitch 0.85 et
            // 1.1 gérées par le moteur de variantes).
            SoundEvent::ChiseledBookshelfInsert => sound(
                SoundName("block.chiseled_bookshelf", "insert"),
                &[
                    "block/chiseled_bookshelf/insert1",
                    "block/chiseled_bookshelf/insert2",
                    "block/chiseled_bookshelf/insert3",
                    "block/chiseled_bookshelf/insert4",
                ],
                SoundCategory::Blocks,
                0.8,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            SoundEvent::ChiseledBookshelfInsertEnchanted => sound(
                SoundName("block.chiseled_bookshelf", "insert_enchanted"),
                &[
                    "block/chiseled_bookshelf/insert_enchanted1",
                    "block/chiseled_bookshelf/insert_enchanted2",
                    "block/chiseled_bookshelf/insert_enchanted3",
                    "block/chiseled_bookshelf/insert_enchanted4",
                ],
                SoundCategory::Blocks,
                0.8,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            SoundEvent::ChiseledBookshelfPickup => sound(
                SoundName("block.chiseled_bookshelf", "pickup"),
                &[
                    "block/chiseled_bookshelf/pickup1",
                    "block/chiseled_bookshelf/pickup2",
                    "block/chiseled_bookshelf/pickup3",
                ],
                SoundCategory::Blocks,
                0.8,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            SoundEvent::ChiseledBookshelfPickupEnchanted => sound(
                SoundName("block.chiseled_bookshelf", "pickup_enchanted"),
                &[
                    "block/chiseled_bookshelf/pickup_enchanted1",
                    "block/chiseled_bookshelf/pickup_enchanted2",
                    "block/chiseled_bookshelf/pickup_enchanted3",
                ],
                SoundCategory::Blocks,
                0.8,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            // `SoundType.DECORATED_POT_CRACKED` : casse par un outil sans
            // soie (`getSoundType` renvoie `DECORATED_POT_CRACKED`).
            SoundEvent::DecoratedPotShatter => sound(
                SoundName("block.decorated_pot", "shatter"),
                &[
                    "block/decorated_pot/shatter1",
                    "block/decorated_pot/shatter2",
                    "block/decorated_pot/shatter3",
                    "block/decorated_pot/shatter4",
                    "block/decorated_pot/shatter5",
                    "block/decorated_pot/shatter6",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Break),
            ),
            // `BrushItem.onUseTick` : `playSound(player, pos, sound, BLOCKS)`
            // (volume d'appel 1.0, pitch 1.0) ; `sounds.json` porte volume/pitch
            // propres : sand/gravel 0.6/0.6, generic 0.4/0.8.
            SoundEvent::BrushGeneric => sound(
                SoundName("item.brush.brushing", "generic"),
                &[
                    "item/brush/brushing_generic1",
                    "item/brush/brushing_generic2",
                    "item/brush/brushing_generic3",
                    "item/brush/brushing_generic4",
                ],
                SoundCategory::Blocks,
                0.4,
                0.8,
                true,
                false,
                Synth::block(Material::Sand, Action::Place),
            ),
            SoundEvent::BrushSand => sound(
                SoundName("item.brush.brushing", "sand"),
                &[
                    "item/brush/brushing_sand1",
                    "item/brush/brushing_sand2",
                    "item/brush/brushing_sand3",
                    "item/brush/brushing_sand4",
                ],
                SoundCategory::Blocks,
                0.6,
                0.6,
                true,
                false,
                Synth::block(Material::Sand, Action::Place),
            ),
            SoundEvent::BrushGravel => sound(
                SoundName("item.brush.brushing", "gravel"),
                &[
                    "item/brush/brushing_gravel1",
                    "item/brush/brushing_gravel2",
                    "item/brush/brushing_gravel3",
                    "item/brush/brushing_gravel4",
                ],
                SoundCategory::Blocks,
                0.6,
                0.6,
                true,
                false,
                Synth::block(Material::Sand, Action::Place),
            ),
            // `LevelRenderer` événement 3008 : `playLocalSound(pos,
            // BRUSH_*_COMPLETED, PLAYERS, 1.0F, 1.0F, false)`.
            SoundEvent::BrushSandComplete => sound(
                SoundName("item.brush.brushing.sand", "complete"),
                &[
                    "item/brush/brush_sand_complete1",
                    "item/brush/brush_sand_complete2",
                    "item/brush/brush_sand_complete3",
                    "item/brush/brush_sand_complete4",
                    "item/brush/brush_sand_complete5",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Sand, Action::Place),
            ),
            SoundEvent::BrushGravelComplete => sound(
                SoundName("item.brush.brushing.gravel", "complete"),
                &[
                    "item/brush/brushing_gravel_complete1",
                    "item/brush/brushing_gravel_complete2",
                    "item/brush/brushing_gravel_complete3",
                    "item/brush/brushing_gravel_complete4",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Sand, Action::Place),
            ),
            SoundEvent::CandleAmbient => sound(
                SoundName("block.candle.ambient", ""),
                &[
                    "block/candle/ambient1",
                    "block/candle/ambient2",
                    "block/candle/ambient3",
                    "block/candle/ambient4",
                    "block/candle/ambient5",
                    "block/candle/ambient6",
                    "block/candle/ambient7",
                    "block/candle/ambient8",
                    "block/candle/ambient9",
                ],
                SoundCategory::Blocks,
                // `AbstractCandleBlock.addParticlesAndSound` : `1.0 + rand`
                // et `rand × 0.7 + 0.3` portés par `AmbientSoundEvent`.
                1.0,
                1.0,
                true,
                false, // ponctuel (`animateTick`)
                Synth::block(Material::Plant, Action::Ambient),
            ),
            SoundEvent::CandleExtinguish => sound(
                SoundName("block.candle.extinguish", ""),
                &[
                    "block/candle/extinguish1",
                    "block/candle/extinguish2",
                    "block/candle/extinguish3",
                ],
                SoundCategory::Blocks,
                // `AbstractCandleBlock.extinguish` : volume 1.0, pitch 1.0.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Splash),
            ),
            // `DripstoneFallAndLandParticle.postMoveUpdate` :
            // `playLocalSound(..., f = randomBetween(0.3F, 1.0F), 1.0F)`.
            // `sounds.json` n'impose ni volume ni pitch (1.0 chacun).
            SoundEvent::PointedDripstoneDripWater => SoundSpec {
                name: SoundName("block.pointed_dripstone", "drip_water"),
                files: &[
                    "block/pointed_dripstone/drip_water1",
                    "block/pointed_dripstone/drip_water2",
                    "block/pointed_dripstone/drip_water3",
                    "block/pointed_dripstone/drip_water4",
                    "block/pointed_dripstone/drip_water5",
                    "block/pointed_dripstone/drip_water6",
                    "block/pointed_dripstone/drip_water7",
                    "block/pointed_dripstone/drip_water8",
                    "block/pointed_dripstone/drip_water9",
                    "block/pointed_dripstone/drip_water10",
                    "block/pointed_dripstone/drip_water11",
                    "block/pointed_dripstone/drip_water12",
                    "block/pointed_dripstone/drip_water13",
                    "block/pointed_dripstone/drip_water14",
                    "block/pointed_dripstone/drip_water15",
                ],
                category: SoundCategory::Blocks,
                volume: 0.65,
                pitch: 1.0,
                volume_range: (0.3, 1.0),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            SoundEvent::PointedDripstoneDripLava => SoundSpec {
                name: SoundName("block.pointed_dripstone", "drip_lava"),
                files: &[
                    "block/pointed_dripstone/drip_lava1",
                    "block/pointed_dripstone/drip_lava2",
                    "block/pointed_dripstone/drip_lava3",
                    "block/pointed_dripstone/drip_lava4",
                    "block/pointed_dripstone/drip_lava5",
                    "block/pointed_dripstone/drip_lava6",
                ],
                category: SoundCategory::Blocks,
                volume: 0.65,
                pitch: 1.0,
                volume_range: (0.3, 1.0),
                pitch_range: (1.0, 1.0),
                attenuation_distance: 16.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Lava, Action::Ambient),
            },
            SoundEvent::PointedDripstoneLand => sound(
                SoundName("block.pointed_dripstone", "land"),
                &[
                    "block/pointed_dripstone/land1",
                    "block/pointed_dripstone/land2",
                    "block/pointed_dripstone/land3",
                    "block/pointed_dripstone/land4",
                    "block/pointed_dripstone/land5",
                ],
                SoundCategory::Blocks,
                // `LevelRenderer.levelEvent(1045)` : volume 2.0, pitch
                // `random × 0.1 + 0.9` (tiré par l'appelant).
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Break),
            ),
            SoundEvent::PointedDripstoneDripLavaIntoCauldron => sound(
                SoundName("block.pointed_dripstone", "drip_lava_into_cauldron"),
                &[
                    "block/pointed_dripstone/drip_lava_cauldron1",
                    "block/pointed_dripstone/drip_lava_cauldron2",
                    "block/pointed_dripstone/drip_lava_cauldron3",
                    "block/pointed_dripstone/drip_lava_cauldron4",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Lava, Action::Ambient),
            ),
            SoundEvent::PointedDripstoneDripWaterIntoCauldron => sound(
                SoundName("block.pointed_dripstone", "drip_water_into_cauldron"),
                &[
                    "block/pointed_dripstone/drip_water_cauldron1",
                    "block/pointed_dripstone/drip_water_cauldron2",
                    "block/pointed_dripstone/drip_water_cauldron3",
                    "block/pointed_dripstone/drip_water_cauldron4",
                    "block/pointed_dripstone/drip_water_cauldron5",
                    "block/pointed_dripstone/drip_water_cauldron6",
                    "block/pointed_dripstone/drip_water_cauldron7",
                    "block/pointed_dripstone/drip_water_cauldron8",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            // `HoneyFallAndLandParticle.postMoveUpdate` : `BEEHIVE_DRIP`
            // (`sounds.json` : volume 0.3, pitch 0.7/0.9 selon la variante) ×
            // volume d'appel `randomBetween(0.3F, 1.0F)`, pitch 1.0.
            SoundEvent::BeehiveDrip => SoundSpec {
                name: SoundName("block.beehive", "drip"),
                files: &[
                    "block/beehive/drip1",
                    "block/beehive/drip2",
                    "block/beehive/drip3",
                    "block/beehive/drip4",
                    "block/beehive/drip5",
                    "block/beehive/drip6",
                ],
                category: SoundCategory::Blocks,
                volume: 0.195,
                pitch: 0.8,
                volume_range: (0.09, 0.3),
                pitch_range: (0.7, 0.9),
                attenuation_distance: 8.0,
                positional: true,
                looping: false,
                synth: Synth::block(Material::Water, Action::Splash),
            },
            SoundEvent::AmethystBlockHit => sound(
                SoundName("block.amethyst_block.hit", ""),
                &[
                    "block/amethyst/step1",
                    "block/amethyst/step2",
                    "block/amethyst/step3",
                    "block/amethyst/step4",
                    "block/amethyst/step5",
                    "block/amethyst/step6",
                    "block/amethyst/step7",
                    "block/amethyst/step8",
                    "block/amethyst/step9",
                    "block/amethyst/step10",
                    "block/amethyst/step11",
                    "block/amethyst/step12",
                ],
                SoundCategory::Blocks,
                // `AmethystBlock.onProjectileHit` : volume 1.0, pitch
                // `0.5 + rand × 1.2` (passé par l'appelant).
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Glass, Action::Break),
            ),
            SoundEvent::AmethystBlockChime => sound(
                SoundName("block.amethyst_block.chime", ""),
                &["block/amethyst/shimmer"],
                SoundCategory::Blocks,
                // Entrée `sounds.json` volume 0.2 ; l'appel passe 1.0.
                0.2,
                1.0,
                true,
                false,
                Synth::block(Material::Glass, Action::Place),
            ),
            SoundEvent::BigDripleafTiltDown => sound(
                SoundName("block.big_dripleaf.tilt_down", ""),
                &[
                    "block/big_dripleaf/tilt_down1",
                    "block/big_dripleaf/tilt_down2",
                    "block/big_dripleaf/tilt_down3",
                    "block/big_dripleaf/tilt_down4",
                    "block/big_dripleaf/tilt_down5",
                ],
                SoundCategory::Blocks,
                // `BigDripleafBlock.playTiltSound` : volume 1.0, pitch
                // `randomBetween(0.8, 1.2)` (passé par l'appelant).
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Place),
            ),
            SoundEvent::BigDripleafTiltUp => sound(
                SoundName("block.big_dripleaf.tilt_up", ""),
                &[
                    "block/big_dripleaf/tilt_up1",
                    "block/big_dripleaf/tilt_up2",
                    "block/big_dripleaf/tilt_up3",
                    "block/big_dripleaf/tilt_up4",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Place),
            ),
            SoundEvent::TridentThunder => sound(
                SoundName("item.trident.thunder", ""),
                &["item/trident/thunder1", "item/trident/thunder2"],
                SoundCategory::Weather,
                // `LightningRodBlock.onProjectileHit` : volume 5.0, pitch 1.0.
                5.0,
                1.0,
                true,
                false,
                Synth::block(Material::Lava, Action::Break),
            ),

            // ── Objets ──────────────────────────────────────────────────────
            SoundEvent::ItemPickup => sound(
                SoundName("entity.item.pickup", ""),
                &["random/pop"],
                SoundCategory::Player,
                // `ClientPacketListener.handleTakeItemEntity` : volume 0.2,
                // pitch `(rand − rand) × 1.4 + 2.0` (borné à 2.0).
                0.2,
                2.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            )
            .with_pitch_range(0.6, 3.4),
            SoundEvent::ItemFrameAddItem => sound(
                SoundName("entity.item_frame.add_item", ""),
                &[
                    "entity/itemframe/add_item1",
                    "entity/itemframe/add_item2",
                    "entity/itemframe/add_item3",
                    "entity/itemframe/add_item4",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            SoundEvent::ItemFrameRemoveItem => sound(
                SoundName("entity.item_frame.remove_item", ""),
                &[
                    "entity/itemframe/remove_item1",
                    "entity/itemframe/remove_item2",
                    "entity/itemframe/remove_item3",
                    "entity/itemframe/remove_item4",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            SoundEvent::ItemFrameRotateItem => sound(
                SoundName("entity.item_frame.rotate_item", ""),
                &[
                    "entity/itemframe/rotate_item1",
                    "entity/itemframe/rotate_item2",
                    "entity/itemframe/rotate_item3",
                    "entity/itemframe/rotate_item4",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            SoundEvent::ItemFramePlace => sound(
                SoundName("entity.item_frame.place", ""),
                &[
                    "entity/itemframe/place1",
                    "entity/itemframe/place2",
                    "entity/itemframe/place3",
                    "entity/itemframe/place4",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            SoundEvent::ItemFrameBreak => sound(
                SoundName("entity.item_frame.break", ""),
                &[
                    "entity/itemframe/break1",
                    "entity/itemframe/break2",
                    "entity/itemframe/break3",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            SoundEvent::PaintingPlace => sound(
                SoundName("entity.painting.place", ""),
                &[
                    "entity/painting/place1",
                    "entity/painting/place2",
                    "entity/painting/place3",
                    "entity/painting/place4",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Place),
            ),
            SoundEvent::PaintingBreak => sound(
                SoundName("entity.painting.break", ""),
                &[
                    "entity/painting/break1",
                    "entity/painting/break2",
                    "entity/painting/break3",
                ],
                SoundCategory::Neutral,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            SoundEvent::ItemEquip => sound(
                SoundName("item.armor.equip_generic", ""),
                &[
                    "item/armor/equip_generic1",
                    "item/armor/equip_generic2",
                    "item/armor/equip_generic3",
                    "item/armor/equip_generic4",
                    "item/armor/equip_generic5",
                    "item/armor/equip_generic6",
                ],
                SoundCategory::Player,
                // `LivingEntity.onEquipItem` : volume 1.0, pitch 1.0.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Place),
            ),
            SoundEvent::ItemEat => sound(
                SoundName("entity.generic.eat", ""),
                &["random/eat1", "random/eat2", "random/eat3"],
                SoundCategory::Player,
                // `LivingEntity.triggerItemUseEffects` : volume
                // `0.5 + 0.5 × rand.nextInt(2)` (0.5 ou 1.0),
                // pitch `(rand − rand) × 0.2 + 1.0`.
                0.75,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Break),
            )
            .with_volume_range(0.5, 1.0)
            .with_pitch_range(0.8, 1.2),
            SoundEvent::ItemDrink => sound(
                SoundName("entity.generic.drink", ""),
                &["random/drink"],
                SoundCategory::Player,
                // `LivingEntity.triggerItemUseEffects` : volume 0.5,
                // pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::TotemUse => sound(
                SoundName("item.totem.use", ""),
                &["item/totem/use_totem"],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Glass, Action::Ambient),
            ),
            SoundEvent::WaxedSignInteractFail => sound(
                SoundName("block.sign.waxed_interact_fail", ""),
                &[
                    "block/sign/waxed_interact_fail1",
                    "block/sign/waxed_interact_fail2",
                    "block/sign/waxed_interact_fail3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Ui),
            ),
            SoundEvent::HoneycombWaxOn => sound(
                SoundName("item.honeycomb.wax_on", ""),
                &[
                    "item/honeycomb/wax_on1",
                    "item/honeycomb/wax_on2",
                    "item/honeycomb/wax_on3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Slime, Action::Place),
            ),
            SoundEvent::DyeUse => sound(
                SoundName("item.dye.use", ""),
                &["item/dye/dye"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::GlowInkSacUse => sound(
                SoundName("item.glow_ink_sac.use", ""),
                &[
                    "item/ink_sac/ink_sac1",
                    "item/ink_sac/ink_sac2",
                    "item/ink_sac/ink_sac3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::InkSacUse => sound(
                SoundName("item.ink_sac.use", ""),
                &[
                    "item/ink_sac/ink_sac1",
                    "item/ink_sac/ink_sac2",
                    "item/ink_sac/ink_sac3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::ShieldBlock => sound(
                SoundName("item.shield.block", ""),
                &[
                    "item/shield/block1",
                    "item/shield/block2",
                    "item/shield/block3",
                    "item/shield/block4",
                    "item/shield/block5",
                ],
                SoundCategory::Player,
                // `LivingEntity.hurt` : volume 1.0,
                // pitch `0.8 + rand × 0.4`.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.8, 1.2),
            SoundEvent::ShieldBreak => sound(
                SoundName("item.shield.break", ""),
                &["random/break"],
                SoundCategory::Player,
                // `Player.hurt` / `LivingEntity.hurt` : volume 0.8,
                // pitch `0.8 + rand × 0.4`.
                0.8,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            .with_pitch_range(0.8, 1.2),
            SoundEvent::BucketFill => sound(
                SoundName("item.bucket.fill", ""),
                &[
                    "item/bucket/fill1",
                    "item/bucket/fill2",
                    "item/bucket/fill3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::BucketEmpty => sound(
                SoundName("item.bucket.empty", ""),
                &[
                    "item/bucket/empty1",
                    "item/bucket/empty2",
                    "item/bucket/empty3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::BottleFill => sound(
                SoundName("item.bottle.fill", ""),
                &[
                    "item/bottle/fill1",
                    "item/bottle/fill2",
                    "item/bottle/fill3",
                    "item/bottle/fill4",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::BottleEmpty => sound(
                SoundName("item.bottle.empty", ""),
                &["item/bottle/empty1", "item/bottle/empty2"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Splash),
            ),
            SoundEvent::BucketFillLava => sound(
                SoundName("item.bucket.fill_lava", ""),
                &[
                    "item/bucket/fill_lava1",
                    "item/bucket/fill_lava2",
                    "item/bucket/fill_lava3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Lava, Action::Splash),
            ),
            SoundEvent::BucketEmptyLava => sound(
                SoundName("item.bucket.empty_lava", ""),
                &[
                    "item/bucket/empty_lava1",
                    "item/bucket/empty_lava2",
                    "item/bucket/empty_lava3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Lava, Action::Splash),
            ),
            SoundEvent::BucketFillPowderSnow => sound(
                SoundName("item.bucket.fill_powder_snow", ""),
                &[
                    "item/bucket/fill_powder_snow1",
                    "item/bucket/fill_powder_snow2",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Snow, Action::Break),
            ),
            SoundEvent::BucketEmptyPowderSnow => sound(
                SoundName("item.bucket.empty_powder_snow", ""),
                &[
                    "item/bucket/empty_powder_snow1",
                    "item/bucket/empty_powder_snow2",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Snow, Action::Splash),
            ),
            SoundEvent::ComposterFill => sound(
                SoundName("block.composter.fill", ""),
                &[
                    "block/composter/fill1",
                    "block/composter/fill2",
                    "block/composter/fill3",
                    "block/composter/fill4",
                ],
                SoundCategory::Blocks,
                // `sounds.json` : volume 0.3, pitch 0.8 sur les 4 variantes.
                0.3,
                0.8,
                true,
                false,
                Synth::block(Material::Plant, Action::Place),
            ),
            SoundEvent::ComposterFillSuccess => sound(
                SoundName("block.composter.fill_success", ""),
                &[
                    "block/composter/fill_success1",
                    "block/composter/fill_success2",
                    "block/composter/fill_success3",
                    "block/composter/fill_success4",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Place),
            ),
            SoundEvent::ComposterEmpty => sound(
                SoundName("block.composter.empty", ""),
                &[
                    "block/composter/empty1",
                    "block/composter/empty2",
                    "block/composter/empty3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Break),
            ),
            SoundEvent::ComposterReady => sound(
                SoundName("block.composter.ready", ""),
                &[
                    "block/composter/ready1",
                    "block/composter/ready2",
                    "block/composter/ready3",
                    "block/composter/ready4",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Place),
            ),
            SoundEvent::SweetBerryPick => sound(
                SoundName("block.sweet_berry_bush.pick_berries", ""),
                &[
                    "item/sweet_berries/pick_from_bush1",
                    "item/sweet_berries/pick_from_bush2",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Break),
            )
            // `0.8F + random.nextFloat() * 0.4F`.
            .with_pitch_range(0.8, 1.2),
            SoundEvent::CaveVinesPick => sound(
                SoundName("block.cave_vines.pick_berries", ""),
                &[
                    "item/sweet_berries/pick_from_bush1",
                    "item/sweet_berries/pick_from_bush2",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Plant, Action::Break),
            )
            // `Mth.randomBetween(random, 0.8F, 1.2F)`.
            .with_pitch_range(0.8, 1.2),
            SoundEvent::ComparatorClick => sound(
                SoundName("block.comparator.click", ""),
                &["random/click"],
                SoundCategory::Blocks,
                // `ComparatorBlock.use` : volume 0.3, pitch 0.5/0.55 passé
                // par l'appelant (`play_at_varied`).
                0.3,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Ui),
            ),
            SoundEvent::RespawnAnchorCharge => sound(
                SoundName("block.respawn_anchor.charge", ""),
                &[
                    "block/respawn_anchor/charge1",
                    "block/respawn_anchor/charge2",
                    "block/respawn_anchor/charge3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            SoundEvent::RespawnAnchorSetSpawn => sound(
                SoundName("block.respawn_anchor.set_spawn", ""),
                &[
                    "block/respawn_anchor/set_spawn1",
                    "block/respawn_anchor/set_spawn2",
                    "block/respawn_anchor/set_spawn3",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Place),
            ),
            SoundEvent::RespawnAnchorAmbient => sound(
                SoundName("block.respawn_anchor.ambient", ""),
                &[
                    "block/respawn_anchor/ambient1",
                    "block/respawn_anchor/ambient2",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Stone, Action::Ambient),
            ),
            SoundEvent::BubbleColumnUpwardsAmbient => sound(
                SoundName("block.bubble_column.upwards_ambient", ""),
                &[
                    "block/bubble_column/upwards_ambient1",
                    "block/bubble_column/upwards_ambient2",
                    "block/bubble_column/upwards_ambient3",
                    "block/bubble_column/upwards_ambient4",
                    "block/bubble_column/upwards_ambient5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Ambient),
            ),
            SoundEvent::BubbleColumnWhirlpoolAmbient => sound(
                SoundName("block.bubble_column.whirlpool_ambient", ""),
                &[
                    "block/bubble_column/whirlpool_ambient1",
                    "block/bubble_column/whirlpool_ambient2",
                    "block/bubble_column/whirlpool_ambient3",
                    "block/bubble_column/whirlpool_ambient4",
                    "block/bubble_column/whirlpool_ambient5",
                ],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Water, Action::Ambient),
            ),
            SoundEvent::BeehiveShear => sound(
                SoundName("block.beehive.shear", ""),
                &["block/beehive/shear"],
                SoundCategory::Blocks,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            SoundEvent::BowShoot => sound(
                SoundName("entity.arrow.shoot", ""),
                &["random/bow"],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            ),
            SoundEvent::ArrowHit => sound(
                SoundName("entity.arrow.hit", ""),
                &[
                    "random/bowhit1",
                    "random/bowhit2",
                    "random/bowhit3",
                    "random/bowhit4",
                ],
                // `Entity.getSoundSource` par défaut (`AbstractArrow` n'override
                // pas) : NEUTRAL.
                SoundCategory::Neutral,
                1.0,
                1.2,
                true,
                false,
                Synth::block(Material::Wood, Action::Break),
            )
            // `AbstractArrow.onHitBlock` : `1.2 / (rand × 0.2 + 0.9)`.
            .with_pitch_range(1.09, 1.33),

            // ── Entités génériques ──────────────────────────────────────────
            SoundEvent::PlayerAttackSweep => sound(
                SoundName("entity.player.attack.sweep", ""),
                &[
                    "entity/player/attack/sweep1",
                    "entity/player/attack/sweep2",
                    "entity/player/attack/sweep3",
                    "entity/player/attack/sweep4",
                    "entity/player/attack/sweep5",
                    "entity/player/attack/sweep6",
                    "entity/player/attack/sweep7",
                ],
                SoundCategory::Player,
                // `sounds.json` : chaque variante porte `volume: 0.7` ;
                // `Player.attack` passe volume 1.0 / pitch 1.0.
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            // `Player.attack` : quatre sons de coup, tous à volume 1.0 /
            // pitch 1.0 ; les entrées `sounds.json` portent 0.6-0.7.
            SoundEvent::PlayerAttackCrit => sound(
                SoundName("entity.player.attack.crit", ""),
                &[
                    "entity/player/attack/crit1",
                    "entity/player/attack/crit2",
                    "entity/player/attack/crit3",
                ],
                SoundCategory::Player,
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerAttackStrong => sound(
                SoundName("entity.player.attack.strong", ""),
                &[
                    "entity/player/attack/strong1",
                    "entity/player/attack/strong2",
                    "entity/player/attack/strong3",
                    "entity/player/attack/strong4",
                    "entity/player/attack/strong5",
                    "entity/player/attack/strong6",
                ],
                SoundCategory::Player,
                // Entrées `strong1..4` à 0.6, `strong5..6` à 0.7 : moyenne
                // pondérée retenue par le moteur (variante tirée au hasard).
                0.633,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerAttackWeak => sound(
                SoundName("entity.player.attack.weak", ""),
                &[
                    "entity/player/attack/weak1",
                    "entity/player/attack/weak2",
                    "entity/player/attack/weak3",
                    "entity/player/attack/weak4",
                ],
                SoundCategory::Player,
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerAttackKnockback => sound(
                SoundName("entity.player.attack.knockback", ""),
                &[
                    "entity/player/attack/knockback1",
                    "entity/player/attack/knockback2",
                    "entity/player/attack/knockback3",
                    "entity/player/attack/knockback4",
                ],
                SoundCategory::Player,
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            // `entity.player.attack.nodamage` réutilise les fichiers `weak*`.
            SoundEvent::PlayerAttackNoDamage => sound(
                SoundName("entity.player.attack.nodamage", ""),
                &[
                    "entity/player/attack/weak1",
                    "entity/player/attack/weak2",
                    "entity/player/attack/weak3",
                    "entity/player/attack/weak4",
                ],
                SoundCategory::Player,
                0.7,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerLevelUp => sound(
                SoundName("entity.player.levelup", ""),
                &["random/levelup"],
                SoundCategory::Player,
                // Entrée `sounds.json` à 1.0 ; l'appelant passe
                // `f × 0.75` (`f = min(niveau, 30) / 30`).
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            ),
            SoundEvent::PlayerHurt => sound(
                SoundName("entity.player.hurt", ""),
                &["damage/hit1", "damage/hit2", "damage/hit3"],
                SoundCategory::Player,
                // `LivingEntity.playHurtSound` : volume 1.0,
                // pitch `getVoicePitch()` = `(rand − rand) × 0.2 + 1.0`.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerHurtDrown => sound(
                SoundName("entity.player.hurt_drown", ""),
                &[
                    "entity/player/hurt/drown1",
                    "entity/player/hurt/drown2",
                    "entity/player/hurt/drown3",
                    "entity/player/hurt/drown4",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerHurtFreeze => sound(
                SoundName("entity.player.hurt_freeze", ""),
                &[
                    "entity/player/hurt/freeze_hurt1",
                    "entity/player/hurt/freeze_hurt2",
                    "entity/player/hurt/freeze_hurt3",
                    "entity/player/hurt/freeze_hurt4",
                    "entity/player/hurt/freeze_hurt5",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerHurtOnFire => sound(
                SoundName("entity.player.hurt_on_fire", ""),
                &[
                    "entity/player/hurt/fire_hurt1",
                    "entity/player/hurt/fire_hurt2",
                    "entity/player/hurt/fire_hurt3",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerHurtSweetBerryBush => sound(
                SoundName("entity.player.hurt_sweet_berry_bush", ""),
                &[
                    "entity/player/hurt/berrybush_hurt1",
                    "entity/player/hurt/berrybush_hurt2",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::ThornsHit => sound(
                SoundName("enchant.thorns.hit", ""),
                &[
                    "enchant/thorns/hit1",
                    "enchant/thorns/hit2",
                    "enchant/thorns/hit3",
                    "enchant/thorns/hit4",
                ],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerBigFall => sound(
                SoundName("entity.player.big_fall", ""),
                &["damage/fallbig"],
                SoundCategory::Player,
                // `LivingEntity.causeFallDamage` : `playSound(sound, 1.0F, 1.0F)`.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerSmallFall => sound(
                SoundName("entity.player.small_fall", ""),
                &["damage/fallsmall"],
                SoundCategory::Player,
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            ),
            SoundEvent::PlayerDeath => sound(
                SoundName("entity.player.death", ""),
                &["damage/hit1", "damage/hit2", "damage/hit3"],
                SoundCategory::Player,
                // `LivingEntity.die` : `getSoundVolume()` = 1.0,
                // pitch `getVoicePitch()` (0.9..1.1).
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::PlayerBurp => sound(
                SoundName("entity.player.burp", ""),
                &["random/burp"],
                SoundCategory::Player,
                // `Player.eat` : volume 0.5, pitch `rand × 0.1 + 0.9`.
                0.5,
                0.95,
                true,
                false,
                Synth::block(Material::Plant, Action::Break),
            )
            .with_pitch_range(0.9, 1.0),
            SoundEvent::XpPickup => sound(
                SoundName("entity.experience_orb.pickup", ""),
                &["random/orb"],
                SoundCategory::Player,
                // `ClientPacketListener.handleTakeItemEntity` (orbe) :
                // volume 0.1, pitch `(rand − rand) × 0.35 + 0.9`.
                0.1,
                0.9,
                true,
                false,
                Synth::block(Material::Ui, Action::Ui),
            )
            .with_pitch_range(0.55, 1.25),
            SoundEvent::MobHurt => sound(
                SoundName("entity.generic.hurt", ""),
                &["damage/hit1", "damage/hit2", "damage/hit3"],
                // `Entity.getSoundSource` par défaut : NEUTRAL (les `Monster`
                // passent HOSTILE via leur profil dédié).
                SoundCategory::Neutral,
                // `LivingEntity.playHurtSound` : volume 1.0, `getVoicePitch()`.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::MobDeath => sound(
                SoundName("entity.generic.death", ""),
                &["damage/hit1", "damage/hit2", "damage/hit3"],
                // `Entity.getSoundSource` par défaut : NEUTRAL.
                SoundCategory::Neutral,
                // `LivingEntity.die` : volume 1.0, `getVoicePitch()`.
                1.0,
                1.0,
                true,
                false,
                Synth::block(Material::Cloth, Action::Break),
            )
            .with_pitch_range(0.9, 1.1),
            SoundEvent::MobAmbient => sound(
                // Aucun fichier Vanilla générique : repli synthétisé documenté
                // (souffle court, timbre neutre) ; le câblage devrait préférer
                // `mob_event` dès que le type de mob est connu.
                SoundName("entity.generic.ambient", ""),
                &[],
                SoundCategory::Neutral,
                0.5,
                0.8,
                true,
                false,
                Synth {
                    amp: 0.18,
                    ..Synth::block(Material::Plant, Action::Ambient)
                },
            ),
            SoundEvent::Explosion => sound(
                SoundName("entity.generic.explode", ""),
                &[
                    "random/explode1",
                    "random/explode2",
                    "random/explode3",
                    "random/explode4",
                ],
                SoundCategory::Blocks,
                // `Explosion.finalizeExplosion` : volume 4.0,
                // pitch `(1 + (rand − rand) × 0.2) × 0.7` (0.56..0.84).
                4.0,
                0.7,
                true,
                false,
                Synth {
                    ms: 700,
                    amp: 0.35,
                    ..Synth::block(Material::Gravel, Action::Break)
                },
            )
            .with_pitch_range(0.56, 0.84),

            // ── Ambiances ───────────────────────────────────────────────────
            SoundEvent::CaveAmbient => sound(
                SoundName("ambient.cave", ""),
                &[
                    "ambient/cave/cave1",
                    "ambient/cave/cave2",
                    "ambient/cave/cave3",
                    "ambient/cave/cave4",
                    "ambient/cave/cave5",
                    "ambient/cave/cave6",
                    "ambient/cave/cave7",
                    "ambient/cave/cave8",
                    "ambient/cave/cave9",
                    "ambient/cave/cave10",
                    "ambient/cave/cave11",
                    "ambient/cave/cave12",
                    "ambient/cave/cave13",
                    "ambient/cave/cave14",
                    "ambient/cave/cave15",
                    "ambient/cave/cave16",
                    "ambient/cave/cave17",
                    "ambient/cave/cave18",
                    "ambient/cave/cave19",
                ],
                SoundCategory::Ambient,
                1.0,
                1.0,
                true,
                // `BiomeAmbientSoundsHandler` joue `ambient.cave` en one-shot
                // via `mood_sound` (pas une boucle).
                false,
                Synth::ambient(Material::Stone),
            ),
            // Alias : même ambiance que `UnderwaterLoop`.
            SoundEvent::UnderwaterAmbient => SoundEvent::UnderwaterLoop.spec(),
            SoundEvent::NetherAmbient => sound(
                SoundName("ambient.nether", ""),
                &[
                    "ambient/nether/nether_wastes/ambience",
                    "ambient/nether/crimson_forest/ambience",
                    "ambient/nether/warped_forest/ambience",
                    "ambient/nether/soulsand_valley/ambience",
                ],
                SoundCategory::Ambient,
                1.0,
                1.0,
                true,
                true,
                Synth::ambient(Material::Lava),
            ),

            // ── Mobs (table `MOB_PROFILES`) ────────────────────────────────
            SoundEvent::Mob(mob) => mob.spec(),
        }
    }
}

impl MobSound {
    /// Résolution d'un son de mob (`entity.<kind>.<action>`).
    fn spec(self) -> SoundSpec {
        // `MobSound` ne peut être construit que par `mob_event`, qui a déjà
        // validé la fiche : le repli évite toute panique si la table évolue.
        let Some(profile) = mob_profile(self.kind) else {
            return SoundEvent::MobAmbient.spec();
        };
        let files = profile.files(self.action);
        if files.is_empty() {
            return SoundEvent::MobAmbient.spec();
        }
        let mat = match profile.category {
            SoundCategory::Hostile => Material::Stone,
            _ => Material::Plant,
        };
        let action = match self.action {
            MobSoundAction::Ambient => Action::Ambient,
            MobSoundAction::Hurt | MobSoundAction::Death | MobSoundAction::Attack => Action::Break,
            MobSoundAction::Step => Action::Step,
        };
        // `Entity.playStepSound` : volume `SoundType.volume × 0.15` (pas
        // `getSoundVolume()`), sauf `IronGolem.playStepSound` (1.0).
        // `Mob.playAmbientSound` / `LivingEntity.playHurtSound` / `die` :
        // `getSoundVolume()` du mob et pitch `getVoicePitch()` (1.0 ± 0.1).
        let (volume, pitch, volume_range, pitch_range) = match self.action {
            MobSoundAction::Step if profile.kind == "iron_golem" => {
                (1.0, 1.0, (1.0, 1.0), (1.0, 1.0))
            }
            MobSoundAction::Step => (0.15, 1.0, (0.15, 0.15), (1.0, 1.0)),
            MobSoundAction::Ambient | MobSoundAction::Hurt | MobSoundAction::Death => (
                profile.volume,
                profile.pitch,
                (profile.volume, profile.volume),
                (0.9, 1.1),
            ),
            MobSoundAction::Attack => (
                profile.volume,
                profile.pitch,
                (profile.volume, profile.volume),
                (profile.pitch, profile.pitch),
            ),
        };
        let mut spec = sound(
            SoundName(
                match profile.kind {
                    "zombie" => "entity.zombie",
                    "skeleton" => "entity.skeleton",
                    "creeper" => "entity.creeper",
                    "cow" => "entity.cow",
                    "pig" => "entity.pig",
                    "strider" => "entity.strider",
                    "sheep" => "entity.sheep",
                    "chicken" => "entity.chicken",
                    "spider" => "entity.spider",
                    "enderman" => "entity.enderman",
                    "piglin" => "entity.piglin",
                    "villager" => "entity.villager",
                    "wolf" => "entity.wolf",
                    "cat" => "entity.cat",
                    "horse" => "entity.horse",
                    "blaze" => "entity.blaze",
                    "ghast" => "entity.ghast",
                    "slime" => "entity.slime",
                    "wither" => "entity.wither",
                    "enderdragon" => "entity.ender_dragon",
                    _ => "entity.generic",
                },
                self.action.action(),
            ),
            files,
            profile.category,
            volume,
            pitch,
            true,
            false, // les ambiances de mob sont ponctuelles (pas des boucles)
            Synth::block(mat, action),
        );
        spec.volume_range = volume_range;
        spec.pitch_range = pitch_range;
        spec
    }
}

/// Événements d'eau d'un changement d'état dans l'eau :
/// entrée (éclaboussure, renforcée à grande vitesse) ou sortie.
///
/// Renvoie `None` si l'état ne change pas (le moteur garde alors l'ambiance).
pub fn water_transition(was_in_water: bool, in_water: bool, fast: bool) -> Option<SoundEvent> {
    match (was_in_water, in_water) {
        (false, true) => Some(if fast {
            SoundEvent::HeavySplash
        } else {
            SoundEvent::Splash
        }),
        (true, false) => Some(SoundEvent::UnderwaterExit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les sons de blocs reprennent le nom et les fichiers Vanilla du type,
    /// avec la bonne catégorie (`PLAYERS` pour les pas, `BLOCKS` pour
    /// casse/coup/pose) et les formules de volume/pitch de l'appelant.
    #[test]
    fn note_block_instruments_et_pitch() {
        for (instrument, file) in [
            ("harp", "note/harp2"),
            ("basedrum", "note/bd"),
            ("bass", "note/bassattack"),
            ("snare", "note/snare"),
            ("hat", "note/hat"),
            ("bell", "note/bell"),
            ("flute", "note/flute"),
            ("guitar", "note/guitar"),
            ("chime", "note/icechime"),
            ("xylophone", "note/xylobone"),
            ("iron_xylophone", "note/iron_xylophone"),
            ("cow_bell", "note/cow_bell"),
            ("didgeridoo", "note/didgeridoo"),
            ("bit", "note/bit"),
            ("banjo", "note/banjo"),
            ("pling", "note/pling"),
        ] {
            let spec = SoundEvent::NoteBlockInstrument { instrument, note: 12 }.spec();
            assert_eq!(
                spec.name.to_string(),
                format!("block.note_block.{instrument}")
            );
            assert_eq!(spec.files, &[file], "fichier de l'instrument {instrument}");
            assert!((spec.pitch - 1.0).abs() < 1e-6, "note 12 = pitch 1");
        }
        // `NoteBlock.getPitchFromNote` : 2^((note−12)/12).
        let low = SoundEvent::NoteBlockInstrument { instrument: "harp", note: 0 }.spec();
        assert!((low.pitch - 0.5).abs() < 1e-5);
        let high = SoundEvent::NoteBlockInstrument { instrument: "harp", note: 24 }.spec();
        assert!((high.pitch - 2.0).abs() < 1e-5);
    }

    #[test]
    fn spec_de_bloc_vanilla() {
        let step = SoundEvent::of_type(sound_type::WOOD, BlockAction::Step).spec();
        assert_eq!(format!("{}", step.name), "block.wood.step");
        assert_eq!(step.files[0], "step/wood1");
        assert_eq!(step.category, SoundCategory::Player);
        assert!(step.positional && !step.looping);
        // `Entity.playStepSound` : `volume × 0.15`.
        assert!((step.volume - 0.15).abs() < 1e-6);

        let brk = SoundEvent::of_type(sound_type::STONE, BlockAction::Break).spec();
        assert_eq!(format!("{}", brk.name), "block.stone.break");
        assert_eq!(brk.files[0], "dig/stone1");
        assert_eq!(brk.category, SoundCategory::Blocks);
        assert_eq!(brk.volume, 1.0);
        assert!((brk.pitch - 0.8).abs() < 1e-6);

        let place = SoundEvent::of_type(sound_type::ANVIL, BlockAction::Place).spec();
        assert_eq!(format!("{}", place.name), "block.anvil.place");
        // `BlockItem`: `(SoundType.volume + 1) / 2` = 0.65 pour l'enclume.
        assert!((place.volume - 0.65).abs() < 1e-6);
        assert_eq!(place.files, &["random/anvil_land"]);

        // Le metal a un pitch de 1.5 (Vanilla) propagé dans la spec.
        let metal = SoundEvent::of_type(sound_type::METAL, BlockAction::Step).spec();
        assert_eq!(metal.pitch, 1.5);

        let hit = SoundEvent::of_type(sound_type::STONE, BlockAction::Hit).spec();
        assert_eq!(format!("{}", hit.name), "block.stone.hit");
        assert_eq!(hit.files, sound_type::STONE.step_files);
        // `MultiPlayerGameMode` : `(volume + 1) / 8`, `pitch × 0.5`, `BLOCKS`.
        assert!((hit.volume - 0.25).abs() < 1e-6);
        assert!((hit.pitch - 0.5).abs() < 1e-6);
        assert_eq!(hit.category, SoundCategory::Blocks);
    }

    /// `SoundType` à plusieurs groupes : le nom `sounds.json` suit l'action
    /// (`LILY_PAD` → `block.big_dripleaf.*`, cultures → `item.crop.plant`…).
    #[test]
    fn noms_des_types_multi_groupes() {
        let lily = SoundEvent::of_type(sound_type::LILY_PAD, BlockAction::Break).spec();
        assert_eq!(format!("{}", lily.name), "block.big_dripleaf.break");
        let lily_place = SoundEvent::of_type(sound_type::LILY_PAD, BlockAction::Place).spec();
        assert_eq!(format!("{}", lily_place.name), "block.lily_pad.place");

        let crop_place = SoundEvent::of_type(sound_type::CROP, BlockAction::Place).spec();
        assert_eq!(format!("{}", crop_place.name), "item.crop.plant");
        assert_eq!(
            crop_place.files,
            &[
                "item/plant/crop1",
                "item/plant/crop2",
                "item/plant/crop3",
                "item/plant/crop4",
                "item/plant/crop5",
                "item/plant/crop6"
            ]
        );
        let crop_step = SoundEvent::of_type(sound_type::CROP, BlockAction::Step).spec();
        assert_eq!(format!("{}", crop_step.name), "block.grass.step");

        let wart_place = SoundEvent::of_type(sound_type::NETHER_WART, BlockAction::Place).spec();
        assert_eq!(format!("{}", wart_place.name), "item.nether_wart.plant");
        let wart_step = SoundEvent::of_type(sound_type::NETHER_WART, BlockAction::Step).spec();
        assert_eq!(format!("{}", wart_step.name), "block.stone.step");

        let bud_step = SoundEvent::of_type(sound_type::AMETHYST_BUD, BlockAction::Step).spec();
        assert_eq!(format!("{}", bud_step.name), "block.amethyst_cluster.step");
        assert_eq!(bud_step.files.len(), 14);
    }

    /// Résolution par id de bloc (`SoundType` trouvé par le nom).
    #[test]
    fn spec_depuis_id_de_bloc() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let ev = SoundEvent::of_block(crate::world::chunk::BLOCK_OAK_PLANKS, BlockAction::Break);
        assert_eq!(format!("{}", ev.spec().name), "block.wood.break");
        let ev = SoundEvent::of_block(crate::world::chunk::BLOCK_GRASS_BLOCK, BlockAction::Step);
        assert_eq!(format!("{}", ev.spec().name), "block.grass.step");
        // L'air ne produit aucun son.
        assert!(
            SoundEvent::of_block(crate::world::chunk::BLOCK_AIR, BlockAction::Step)
                .spec()
                .synth
                .is_silent()
        );
    }

    /// Eau : éclaboussures, nage, ambiance sous l'eau (boucle), entrée/sortie.
    #[test]
    fn spec_eau() {
        let splash = SoundEvent::Splash.spec();
        assert_eq!(format!("{}", splash.name), "entity.player.splash");
        assert_eq!(splash.files, &["liquid/splash", "liquid/splash2"]);
        assert_eq!(splash.category, SoundCategory::Player);
        assert!(
            !splash.synth.is_silent(),
            "repli synthétisé pour l'éclaboussure"
        );

        let heavy = SoundEvent::HeavySplash.spec();
        assert_eq!(heavy.files, &["liquid/heavy_splash"]);
        assert!(
            heavy.synth.amp > splash.synth.amp,
            "éclaboussure rapide plus forte"
        );

        let swim = SoundEvent::Swim.spec();
        assert_eq!(swim.files.len(), 14, "liquid/swim5..18 en Vanilla");
        assert_eq!(swim.files[0], "liquid/swim5");
        assert_eq!(swim.files[13], "liquid/swim18");

        let enter = SoundEvent::UnderwaterEnter.spec();
        assert_eq!(enter.files[0], "ambient/underwater/enter1");
        assert_eq!(enter.category, SoundCategory::Ambient);
        let exit = SoundEvent::UnderwaterExit.spec();
        assert_eq!(exit.files[0], "ambient/underwater/exit1");

        let amb = SoundEvent::UnderwaterLoop.spec();
        assert!(amb.looping, "l'ambiance sous l'eau doit boucler");
        assert_eq!(amb.files, &["ambient/underwater/underwater_ambience"]);
        // `sounds.json` : `volume: 0.65` sur l'entrée.
        assert!((amb.volume - 0.65).abs() < 1e-6);
        // `enter*` : 0.8 ; `exit*` : 0.5 (volumes par entrée de `sounds.json`).
        assert!((enter.volume - 0.8).abs() < 1e-6);
        assert!((exit.volume - 0.5).abs() < 1e-6);
    }

    /// Lave : ambiance/pop/extinction, toujours étouffés (passe-bas très bas)
    /// et moins forts que les sons d'eau.
    #[test]
    fn spec_lave_etouffee() {
        let water = SoundEvent::WaterAmbient.spec();
        let lava = SoundEvent::LavaAmbient.spec();
        assert_eq!(lava.files, &["liquid/lava"]);
        // `LavaFluid.animateTick` : `SoundSource.BLOCKS` (et non AMBIENT).
        assert_eq!(lava.category, SoundCategory::Blocks);
        assert_eq!(water.category, SoundCategory::Blocks);
        assert!(
            (water.volume - 0.875).abs() < 1e-6,
            "volume d'eau médian : {}",
            water.volume
        );
        assert_eq!(water.volume_range, (0.75, 1.0));
        assert_eq!(water.pitch_range, (0.5, 1.5));
        assert!(
            !lava.looping,
            "`block.lava.ambient` est ponctuelle en Vanilla"
        );
        assert!(
            lava.synth.lp < water.synth.lp * 0.5,
            "lave non étouffée : lp {} vs eau {}",
            lava.synth.lp,
            water.synth.lp
        );
        assert!(lava.synth.lp < 0.1, "lave : passe-bas {}", lava.synth.lp);
        let pop = SoundEvent::LavaPop.spec();
        assert_eq!(pop.files, &["liquid/lavapop"]);
        assert_eq!(pop.category, SoundCategory::Blocks);
        let fizz = SoundEvent::LavaExtinguish.spec();
        assert_eq!(fizz.files, &["random/fizz"]);
        // `LevelRenderer.handleLevelEvent(1501)` : `2.6 + (r1 − r2) × 0.8`,
        // borné à 2.0 par `SoundEngine.calculatePitch`.
        assert_eq!(fizz.pitch_range, (1.8, 3.4));
        assert!((fizz.pitch - 2.0).abs() < 1e-6);
    }

    /// Sons locaux des gouttes de dripstone (`drip_water`/`drip_lava`) et du
    /// miel (`beehive.drip`) émis par l'atterrissage des particules.
    #[test]
    fn spec_gouttes_dripstone_et_miel() {
        let land = SoundEvent::PointedDripstoneLand.spec();
        assert_eq!(format!("{}", land.name), "block.pointed_dripstone.land");
        assert_eq!(land.files.len(), 5);
        assert_eq!(land.files[0], "block/pointed_dripstone/land1");
        assert_eq!(land.category, SoundCategory::Blocks);
        assert!(land.positional && !land.looping);
        let lava_cauldron =
            SoundEvent::PointedDripstoneDripLavaIntoCauldron.spec();
        assert_eq!(
            format!("{}", lava_cauldron.name),
            "block.pointed_dripstone.drip_lava_into_cauldron"
        );
        assert_eq!(lava_cauldron.files.len(), 4);
        assert_eq!(
            lava_cauldron.files[0],
            "block/pointed_dripstone/drip_lava_cauldron1"
        );
        let water_cauldron =
            SoundEvent::PointedDripstoneDripWaterIntoCauldron.spec();
        assert_eq!(
            format!("{}", water_cauldron.name),
            "block.pointed_dripstone.drip_water_into_cauldron"
        );
        assert_eq!(water_cauldron.files.len(), 8);
        assert_eq!(
            water_cauldron.files[7],
            "block/pointed_dripstone/drip_water_cauldron8"
        );
        assert_eq!(water_cauldron.category, SoundCategory::Blocks);
        let water = SoundEvent::PointedDripstoneDripWater.spec();
        assert_eq!(format!("{}", water.name), "block.pointed_dripstone.drip_water");
        assert_eq!(water.files.len(), 15);
        assert_eq!(water.volume_range, (0.3, 1.0));
        assert_eq!(water.pitch_range, (1.0, 1.0));
        assert_eq!(water.category, SoundCategory::Blocks);

        let lava = SoundEvent::PointedDripstoneDripLava.spec();
        assert_eq!(format!("{}", lava.name), "block.pointed_dripstone.drip_lava");
        assert_eq!(lava.files.len(), 6);
        assert_eq!(lava.volume_range, (0.3, 1.0));

        let honey = SoundEvent::BeehiveDrip.spec();
        assert_eq!(format!("{}", honey.name), "block.beehive.drip");
        assert_eq!(honey.files.len(), 6);
        assert_eq!(honey.attenuation_distance, 8.0);
        // `sounds.json` : volume 0.3 × volume d'appel 0.3..1.0.
        assert!((honey.volume_range.0 - 0.09).abs() < 1e-6);
        assert!((honey.volume_range.1 - 0.3).abs() < 1e-6);
    }

    /// Sons d'interaction corrigés d'après `sounds.json` : levier
    /// (`random/click`), pistons (`extend` → `out`, `contract` → `in`) et
    /// jukebox (événement `music_disc.*`, pas `block.jukebox.play`).
    #[test]
    fn spec_interactions_vanilla() {
        let lever = SoundEvent::LeverClick.spec();
        assert_eq!(format!("{}", lever.name), "block.lever.click");
        assert_eq!(lever.files, &["random/click"]);

        let piston_out = SoundEvent::PistonExtend.spec();
        assert_eq!(format!("{}", piston_out.name), "block.piston.extend");
        assert_eq!(piston_out.files, &["tile/piston/out"]);
        let piston_in = SoundEvent::PistonRetract.spec();
        assert_eq!(format!("{}", piston_in.name), "block.piston.contract");
        assert_eq!(piston_in.files, &["tile/piston/in"]);

        let disc = SoundEvent::JukeboxPlay.spec();
        assert_eq!(format!("{}", disc.name), "music_disc.13");
        assert_eq!(disc.category, SoundCategory::Records);

        let thunder = SoundEvent::WeatherThunder.spec();
        assert_eq!(format!("{}", thunder.name), "entity.lightning_bolt.thunder");
        assert_eq!(thunder.category, SoundCategory::Weather);
        assert_eq!(thunder.files[0], "ambient/weather/thunder1");
    }

    /// Les sons de menus ne sont pas spatialisés et passent par `MASTER`
    /// (`SimpleSoundInstance.forUI`).
    #[test]
    fn spec_ui_non_spatialise() {
        let ui = SoundEvent::UiClick.spec();
        assert!(!ui.positional);
        assert_eq!(ui.category, SoundCategory::Master);
        assert_eq!(ui.files, &["random/click_stereo"]);
        // `SimpleSoundInstance.forUI` : volume par défaut 0.25.
        assert!((ui.volume - 0.25).abs() < 1e-6);
        assert!(ui.synth.ms <= 60, "clic court");
    }

    /// Les événements ponctuels de base ne bouclent pas ; seules les ambiances
    /// dédiées (`ambient.underwater.loop`, pluie, portail, grotte, Nether) le
    /// font (cf. `boucles_des_nouvelles_ambiances`).
    #[test]
    fn seule_l_ambiance_sous_l_eau_boucle() {
        assert!(SoundEvent::UnderwaterLoop.spec().looping);
        let one_shot = [
            SoundEvent::WaterAmbient,
            SoundEvent::LavaAmbient,
            SoundEvent::Splash,
            SoundEvent::HeavySplash,
            SoundEvent::Swim,
            SoundEvent::UnderwaterEnter,
            SoundEvent::UnderwaterExit,
            SoundEvent::LavaPop,
            SoundEvent::LavaExtinguish,
            SoundEvent::UiClick,
            SoundEvent::of_type(sound_type::STONE, BlockAction::Break),
        ];
        for ev in one_shot {
            assert!(!ev.spec().looping, "{:?} ne doit pas boucler", ev);
        }
    }

    /// Nouvelles ambiances `FIRE_AMBIENT`, `CANDLE_AMBIENT`,
    /// `CANDLE_EXTINGUISH` : noms et fichiers `sounds.json` réels.
    #[test]
    fn ambiances_feu_et_bougies() {        for (ev, name, file) in [
            (
                SoundEvent::FireAmbient,
                "block.fire.ambient",
                "assets/minecraft/sounds/fire/fire.ogg",
            ),
            (
                SoundEvent::CandleAmbient,
                "block.candle.ambient",
                "assets/minecraft/sounds/block/candle/ambient1.ogg",
            ),
            (
                SoundEvent::CandleExtinguish,
                "block.candle.extinguish",
                "assets/minecraft/sounds/block/candle/extinguish1.ogg",
            ),
        ] {
            let spec = ev.spec();
            assert_eq!(spec.name.0, name);
            assert!(!spec.files.is_empty(), "{name}");
            assert!(spec.positional, "{name}");
            assert!(!spec.looping, "{name} est ponctuel");
            assert!(std::path::Path::new(file).is_file(), "fichier absent {file}");
        }
        assert_eq!(SoundEvent::FireAmbient.spec().volume, 1.0);
        assert_eq!(SoundEvent::CandleAmbient.spec().volume, 1.0);
        assert_eq!(SoundEvent::CandleExtinguish.spec().volume, 1.0);
        assert_eq!(SoundEvent::PortalAmbient.spec().volume, 1.0);
        assert_eq!(SoundEvent::CampfireCrackle.spec().volume, 1.0);
    }

    /// Transitions d'eau : entrée (normale/rapide), sortie, aucun changement.
    #[test]
    fn transitions_d_eau() {
        assert_eq!(
            water_transition(false, true, false),
            Some(SoundEvent::Splash)
        );
        assert_eq!(
            water_transition(false, true, true),
            Some(SoundEvent::HeavySplash)
        );
        assert_eq!(
            water_transition(true, false, false),
            Some(SoundEvent::UnderwaterExit)
        );
        assert_eq!(water_transition(false, false, false), None);
        assert_eq!(water_transition(true, true, true), None);
    }

    /// Détection du fluide d'un bloc (`water`/`lava`).
    #[test]
    fn detection_du_fluide() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::{BLOCK_LAVA, BLOCK_STONE, BLOCK_WATER};
        assert_eq!(fluid(BLOCK_WATER), Some(Fluid::Water));
        assert_eq!(fluid(BLOCK_LAVA), Some(Fluid::Lava));
        assert_eq!(fluid(BLOCK_STONE), None);
    }

    /// Tous les nouveaux événements (hors table de mobs), pour les tests
    /// transverses ci-dessous.
    fn nouveaux_evenements() -> Vec<SoundEvent> {
        vec![
            SoundEvent::UiButtonClick,
            SoundEvent::UiToastIn,
            SoundEvent::UiToastChallengeComplete,
            SoundEvent::UiLoomSelectPattern,
            SoundEvent::UiStonecutterSelectRecipe,
            SoundEvent::BookPageTurn,
            SoundEvent::BookPut,
            SoundEvent::LecternPageTurn,
            SoundEvent::WeatherRain,
            SoundEvent::WeatherThunder,
            SoundEvent::LightningImpact,
            SoundEvent::PortalTrigger,
            SoundEvent::PortalTravel,
            SoundEvent::PortalAmbient,
            SoundEvent::ChestOpen,
            SoundEvent::ChestClose,
            SoundEvent::EnderChestOpen,
            SoundEvent::EnderChestClose,
            SoundEvent::ShulkerBoxOpen,
            SoundEvent::ShulkerBoxClose,
            SoundEvent::EnchantmentTableUse,
            SoundEvent::AnvilUse,
            SoundEvent::AnvilDestroy,
            SoundEvent::AnvilLand,
            SoundEvent::UiLoomTakeResult,
            SoundEvent::UiStonecutterTakeResult,
            SoundEvent::UiCartographyTableTakeResult,
            SoundEvent::WoodenDoorOpen,
            SoundEvent::WoodenDoorClose,
            SoundEvent::IronDoorOpen,
            SoundEvent::IronDoorClose,
            SoundEvent::WoodenTrapdoorOpen,
            SoundEvent::WoodenTrapdoorClose,
            SoundEvent::IronTrapdoorOpen,
            SoundEvent::IronTrapdoorClose,
            SoundEvent::FenceGateOpen,
            SoundEvent::FenceGateClose,
            SoundEvent::ButtonClick,
            SoundEvent::ButtonClickStone,
            SoundEvent::LeverClick,
            SoundEvent::LeverClickOff,
            SoundEvent::BarrelOpen,
            SoundEvent::BarrelClose,
            SoundEvent::PistonExtend,
            SoundEvent::PistonRetract,
            SoundEvent::NoteBlock,
            SoundEvent::JukeboxPlay,
            SoundEvent::CampfireCrackle,
            SoundEvent::FurnaceFireCrackle,
            SoundEvent::BlastFurnaceFireCrackle,
            SoundEvent::SmokerSmoke,
            SoundEvent::FireAmbient,
            SoundEvent::CandleAmbient,
            SoundEvent::CandleExtinguish,
            SoundEvent::ChiseledBookshelfInsert,
            SoundEvent::ChiseledBookshelfInsertEnchanted,
            SoundEvent::ChiseledBookshelfPickup,
            SoundEvent::ChiseledBookshelfPickupEnchanted,
            SoundEvent::DecoratedPotShatter,
            SoundEvent::BrushGeneric,
            SoundEvent::BrushSand,
            SoundEvent::BrushGravel,
            SoundEvent::BrushSandComplete,
            SoundEvent::BrushGravelComplete,
            SoundEvent::ItemPickup,
            SoundEvent::ItemEquip,
            SoundEvent::ItemEat,
            SoundEvent::ItemDrink,
            SoundEvent::TotemUse,
            SoundEvent::WaxedSignInteractFail,
            SoundEvent::HoneycombWaxOn,
            SoundEvent::DyeUse,
            SoundEvent::GlowInkSacUse,
            SoundEvent::InkSacUse,
            SoundEvent::BucketFill,
            SoundEvent::BucketEmpty,
            SoundEvent::BottleFill,
            SoundEvent::BottleEmpty,
            SoundEvent::BucketFillLava,
            SoundEvent::BucketEmptyLava,
            SoundEvent::BucketFillPowderSnow,
            SoundEvent::BucketEmptyPowderSnow,
            SoundEvent::ComposterFill,
            SoundEvent::ComposterFillSuccess,
            SoundEvent::ComposterEmpty,
            SoundEvent::ComposterReady,
            SoundEvent::SweetBerryPick,
            SoundEvent::CaveVinesPick,
            SoundEvent::ComparatorClick,
            SoundEvent::RespawnAnchorCharge,
            SoundEvent::RespawnAnchorSetSpawn,
            SoundEvent::RespawnAnchorAmbient,
            SoundEvent::BubbleColumnUpwardsAmbient,
            SoundEvent::BubbleColumnWhirlpoolAmbient,
            SoundEvent::BeehiveShear,
            SoundEvent::BowShoot,
            SoundEvent::ArrowHit,
            SoundEvent::PlayerHurt,
            SoundEvent::PlayerBigFall,
            SoundEvent::PlayerSmallFall,
            SoundEvent::PlayerAttackSweep,
            SoundEvent::PlayerAttackCrit,
            SoundEvent::PlayerAttackStrong,
            SoundEvent::PlayerAttackWeak,
            SoundEvent::PlayerAttackKnockback,
            SoundEvent::PlayerAttackNoDamage,
            SoundEvent::PlayerLevelUp,
            SoundEvent::PlayerDeath,
            SoundEvent::PlayerBurp,
            SoundEvent::XpPickup,
            SoundEvent::MobHurt,
            SoundEvent::MobDeath,
            SoundEvent::MobAmbient,
            SoundEvent::Explosion,
            SoundEvent::CaveAmbient,
            SoundEvent::UnderwaterAmbient,
            SoundEvent::NetherAmbient,
        ]
    }

    /// Tous les sons de mobs de la table, pour chaque action disponible.
    fn evenements_de_mobs() -> Vec<SoundEvent> {
        let mut out = Vec::new();
        for p in MOB_PROFILES {
            for action in [
                MobSoundAction::Ambient,
                MobSoundAction::Hurt,
                MobSoundAction::Death,
                MobSoundAction::Step,
                MobSoundAction::Attack,
            ] {
                if let Some(ev) = mob_event(p.kind, action) {
                    out.push(ev);
                }
            }
        }
        out
    }

    /// Chaque nouvel événement a des fichiers réels ou un repli synthétisé
    /// documenté (seul `MobAmbient` est dans ce dernier cas).
    #[test]
    fn nouveaux_evenements_ont_un_son() {
        for ev in nouveaux_evenements()
            .into_iter()
            .chain(evenements_de_mobs())
        {
            let spec = ev.spec();
            assert!(
                !spec.files.is_empty() || !spec.synth.is_silent(),
                "{ev:?} n'a ni fichier ni synthèse : {}",
                spec.name
            );
            assert!(
                spec.volume >= 0.0 && spec.pitch > 0.0,
                "{ev:?} : volume/pitch invalides"
            );
        }
        // Cas explicitement synthétisé (aucun `entity.generic.ambient` Vanilla).
        let ambient = SoundEvent::MobAmbient.spec();
        assert!(ambient.files.is_empty());
        assert!(!ambient.synth.is_silent());
    }

    /// Noms `sounds.json` et fichiers réels des sons de bibliothèque sculptée
    /// et de pot décoré (1.20.1).
    #[test]
    fn sons_bibliotheque_sculptee_et_pot_decore() {
        for (ev, name, file) in [
            (
                SoundEvent::ChiseledBookshelfInsert,
                "block.chiseled_bookshelf.insert",
                "assets/minecraft/sounds/block/chiseled_bookshelf/insert1.ogg",
            ),
            (
                SoundEvent::ChiseledBookshelfInsertEnchanted,
                "block.chiseled_bookshelf.insert_enchanted",
                "assets/minecraft/sounds/block/chiseled_bookshelf/insert_enchanted1.ogg",
            ),
            (
                SoundEvent::ChiseledBookshelfPickup,
                "block.chiseled_bookshelf.pickup",
                "assets/minecraft/sounds/block/chiseled_bookshelf/pickup1.ogg",
            ),
            (
                SoundEvent::ChiseledBookshelfPickupEnchanted,
                "block.chiseled_bookshelf.pickup_enchanted",
                "assets/minecraft/sounds/block/chiseled_bookshelf/pickup_enchanted1.ogg",
            ),
            (
                SoundEvent::DecoratedPotShatter,
                "block.decorated_pot.shatter",
                "assets/minecraft/sounds/block/decorated_pot/shatter1.ogg",
            ),
        ] {
            let spec = ev.spec();
            assert_eq!(spec.name.to_string(), name);
            assert!(spec.files.contains(&file.trim_start_matches("assets/minecraft/sounds/").trim_end_matches(".ogg")), "{name} : fichier");
            assert!(std::path::Path::new(file).is_file(), "asset absent {file}");
        }
    }

    /// Sons du bureau de lecture : pose du livre (`item.book.put`) et
    /// tourne-page spatialisé (`item.book.page_turn`, `levelEvent 1043`).
    #[test]
    fn sons_du_bureau_de_lecture() {
        let put = SoundEvent::BookPut.spec();
        assert_eq!(put.name.to_string(), "item.book.put");
        assert_eq!(
            put.files,
            &["item/book/close_put1", "item/book/close_put2"]
        );
        assert_eq!(put.category, SoundCategory::Blocks);
        assert_eq!(put.volume, 1.0);
        assert_eq!(put.pitch, 1.0);
        assert!(put.positional);
        assert!(!put.looping);

        let turn = SoundEvent::LecternPageTurn.spec();
        assert_eq!(turn.name.to_string(), "item.book.page_turn");
        assert_eq!(
            turn.files,
            &[
                "item/book/open_flip1",
                "item/book/open_flip2",
                "item/book/open_flip3"
            ]
        );
        assert_eq!(turn.category, SoundCategory::Blocks);
        assert_eq!(turn.volume, 2.0, "volume 2.0 de sounds.json");
        assert_eq!(turn.pitch_range, (0.9, 1.0));
        assert!(turn.positional, "levelEvent 1043 est spatialisé");
        assert!(!turn.looping);
        for file in put.files.iter().chain(turn.files) {
            let path = format!("assets/minecraft/sounds/{file}.ogg");
            assert!(std::path::Path::new(&path).is_file(), "asset absent {path}");
        }
    }

    /// Aucun chemin ne sort de `assets/minecraft/sounds/` et (si les sons sont
    /// extraits) chaque fichier référencé existe réellement.
    #[test]
    fn chemins_de_sons_dans_les_assets() {
        let root = std::path::Path::new("./assets/minecraft/sounds");
        let check = |files: &[&'static str], name: &str| {
            for f in files {
                assert!(!f.is_empty(), "{name} : chemin vide");
                assert!(!f.starts_with('/'), "{name} : chemin absolu {f}");
                assert!(!f.contains(".."), "{name} : chemin hors assets {f}");
                assert!(!f.ends_with(".ogg"), "{name} : extension incluse {f}");
                assert!(
                    f.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-/".contains(c)),
                    "{name} : caractère inattendu dans {f}"
                );
                if root.is_dir() {
                    let path = root.join(format!("{f}.ogg"));
                    assert!(path.is_file(), "{name} : fichier absent {path:?}");
                }
            }
        };
        for ev in nouveaux_evenements()
            .into_iter()
            .chain(evenements_de_mobs())
        {
            let spec = ev.spec();
            check(spec.files, &spec.name.to_string());
        }
        // Les événements de blocs existants passent aussi le contrôle.
        for ty in [
            sound_type::STONE,
            sound_type::WOOD,
            sound_type::GRASS,
            sound_type::METAL,
            sound_type::ANVIL,
            sound_type::AMETHYST_BLOCK,
            sound_type::LILY_PAD,
            sound_type::CROP,
            sound_type::SWEET_BERRY_BUSH,
            sound_type::NETHER_WART,
            sound_type::AMETHYST_BUD,
            sound_type::CHISELED_BOOKSHELF,
            sound_type::DECORATED_POT,
            sound_type::DECORATED_POT_CRACKED,
        ] {
            for action in [
                BlockAction::Break,
                BlockAction::Step,
                BlockAction::Place,
                BlockAction::Hit,
            ] {
                let spec = SoundEvent::of_type(ty, action).spec();
                check(spec.files, &spec.name.to_string());
            }
        }
    }

    /// Table mob → `entity.<mob>.<action>` : noms, alias et actions absentes.
    #[test]
    fn table_des_mobs() {
        let zombie = mob_event("zombie", MobSoundAction::Hurt)
            .expect("zombie blessé")
            .spec();
        assert_eq!(format!("{}", zombie.name), "entity.zombie.hurt");
        assert_eq!(zombie.files, &["mob/zombie/hurt1", "mob/zombie/hurt2"]);
        assert_eq!(zombie.category, SoundCategory::Hostile);

        let cow = mob_event("Cow", MobSoundAction::Ambient)
            .expect("cow insensible à la casse")
            .spec();
        assert_eq!(format!("{}", cow.name), "entity.cow.ambient");
        assert_eq!(cow.files[0], "mob/cow/say1");

        // Alias Vanilla : `endermen`/`ender_dragon`/`dragon`.
        for alias in ["endermen", "enderman"] {
            let ev = mob_event(alias, MobSoundAction::Death).expect(alias);
            assert_eq!(format!("{}", ev.spec().name), "entity.enderman.death");
        }
        for alias in ["ender_dragon", "dragon", "enderdragon"] {
            let ev = mob_event(alias, MobSoundAction::Hurt).expect(alias);
            assert_eq!(format!("{}", ev.spec().name), "entity.ender_dragon.hurt");
        }

        // Tous les mobs de la table ont au moins blessure/mort ; l'ambiance
        // peut manquer (le golem de fer n'a pas d'`entity.iron_golem.ambient`
        // dans `sounds.json` 1.20.1) — `None` n'est admis que si Vanilla n'a
        // réellement aucun fichier pour l'action.
        for p in MOB_PROFILES {
            for action in [
                MobSoundAction::Ambient,
                MobSoundAction::Hurt,
                MobSoundAction::Death,
            ] {
                match mob_event(p.kind, action) {
                    Some(ev) => assert!(!ev.spec().files.is_empty()),
                    None => assert!(
                        p.files(action).is_empty(),
                        "{} {:?} manquant",
                        p.kind,
                        action
                    ),
                }
            }
            assert!(
                mob_event(p.kind, MobSoundAction::Hurt).is_some()
                    && mob_event(p.kind, MobSoundAction::Death).is_some(),
                "{} : blessure et mort obligatoires",
                p.kind
            );
        }

        // Actions sans fichier Vanilla et mob inconnu : `None` documenté.
        assert_eq!(mob_event("skeleton", MobSoundAction::Attack), None);
        assert_eq!(mob_event("creeper", MobSoundAction::Step), None);
        assert_eq!(mob_event("inconnu", MobSoundAction::Hurt), None);
        assert_eq!(mob_event("", MobSoundAction::Hurt), None);
    }

    /// Formules Vanilla des pas/casses/poses (pas encore câblées).
    #[test]
    fn volumes_et_pitch_vanilla() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(close(step_volume(sound_type::STONE), 0.15));
        assert!(close(step_volume(sound_type::ANVIL), 0.045));
        assert!(close(step_pitch(sound_type::METAL), 1.5));

        assert!(close(break_volume(sound_type::STONE), 1.0));
        assert!(close(break_volume(sound_type::ANVIL), 0.65));
        assert!(close(break_pitch(sound_type::STONE), 0.8));
        assert!(close(break_pitch(sound_type::METAL), 1.2));

        assert!(close(place_volume(sound_type::STONE), 1.0));
        assert!(close(place_volume(sound_type::ANVIL), 0.65));
        assert!(close(place_pitch(sound_type::STONE), 0.8));
        assert!(close(place_pitch(sound_type::METAL), 1.2));

        // Coup de minage : `(volume + 1) / 8`, `pitch × 0.5`.
        assert!(close(hit_volume(sound_type::STONE), 0.25));
        assert!(close(hit_volume(sound_type::ANVIL), 0.1625));
        assert!(close(hit_pitch(sound_type::STONE), 0.5));
        assert!(close(hit_pitch(sound_type::METAL), 0.75));

        // La casse et la pose partagent les mêmes formules.
        for ty in [sound_type::STONE, sound_type::WOOD, sound_type::ANVIL] {
            assert!(close(break_volume(ty), place_volume(ty)));
            assert!(close(break_pitch(ty), place_pitch(ty)));
        }
    }

    /// Les ambiances réellement bouclées le sont ; les événements joués à
    /// cadence (`weather.rain`, `ambient.cave`) restent ponctuels.
    #[test]
    fn boucles_des_nouvelles_ambiances() {
        for ev in [
            SoundEvent::PortalAmbient,
            SoundEvent::UnderwaterAmbient,
            SoundEvent::NetherAmbient,
        ] {
            assert!(ev.spec().looping, "{ev:?} doit boucler");
        }
        for ev in [
            // `tickRain` et `mood_sound` jouent des one-shot, pas des boucles.
            SoundEvent::WeatherRain,
            SoundEvent::CaveAmbient,
            SoundEvent::WeatherThunder,
            SoundEvent::LightningImpact,
            SoundEvent::PortalTrigger,
            SoundEvent::PortalTravel,
            SoundEvent::CampfireCrackle,
            SoundEvent::ItemPickup,
            SoundEvent::PlayerHurt,
            SoundEvent::Explosion,
        ] {
            assert!(!ev.spec().looping, "{ev:?} ne doit pas boucler");
        }
    }

    /// Les alias UI reprennent exactement la spec de `UiClick` (non spatialisé).
    #[test]
    fn alias_ui() {
        assert_eq!(SoundEvent::UiButtonClick.spec(), SoundEvent::UiClick.spec());
        assert_eq!(
            SoundEvent::UnderwaterAmbient.spec(),
            SoundEvent::UnderwaterLoop.spec()
        );
        assert!(!SoundEvent::UiButtonClick.spec().positional);
    }

    /// Sons de chute du joueur (`LivingEntity.causeFallDamage` →
    /// `Player.getFallSounds` : `entity.player.big_fall` si dégâts > 4,
    /// sinon `entity.player.small_fall`, volume 1 / pitch 1).
    #[test]
    fn sons_de_chute_du_joueur() {
        let big = SoundEvent::PlayerBigFall.spec();
        assert_eq!(big.name.to_string(), "entity.player.big_fall");
        assert_eq!(big.files, &["damage/fallbig"]);
        assert_eq!(big.category, SoundCategory::Player);
        assert_eq!(big.volume, 1.0);
        assert_eq!(big.pitch, 1.0);
        assert_eq!(big.pitch_range, (1.0, 1.0));
        let small = SoundEvent::PlayerSmallFall.spec();
        assert_eq!(small.name.to_string(), "entity.player.small_fall");
        assert_eq!(small.files, &["damage/fallsmall"]);
        assert_eq!(small.category, SoundCategory::Player);
        assert_eq!(small.pitch_range, (1.0, 1.0));
    }

    /// Sons de pêche (`sounds.json` 1.20.1) : noms, fichiers, catégorie
    /// `NEUTRAL` (comme `Entity.playSound`) et volumes.
    #[test]
    fn sons_de_peche_vanilla() {
        let throw = SoundEvent::FishingBobberThrow.spec();
        assert_eq!(throw.name.to_string(), "entity.fishing_bobber.throw");
        assert_eq!(throw.files, &["entity/bobber/castfast"]);
        assert_eq!(throw.category, SoundCategory::Neutral);
        assert_eq!(throw.volume, 1.0);
        assert_eq!(throw.pitch, 1.0);

        let retrieve = SoundEvent::FishingBobberRetrieve.spec();
        assert_eq!(
            retrieve.name.to_string(),
            "entity.fishing_bobber.retrieve"
        );
        assert_eq!(
            retrieve.files,
            &["entity/bobber/retrieve1", "entity/bobber/retrieve2"]
        );
        assert_eq!(retrieve.category, SoundCategory::Neutral);
        assert_eq!(retrieve.pitch, 2.4, "pitch d'entrée `sounds.json`");

        let splash = SoundEvent::FishingBobberSplash.spec();
        assert_eq!(splash.name.to_string(), "entity.fishing_bobber.splash");
        assert_eq!(splash.files, &["random/splash"]);
        assert_eq!(splash.category, SoundCategory::Neutral);
        assert_eq!(splash.volume, 0.25, "FishingHook.catchingFish");
        for ev in [
            SoundEvent::FishingBobberThrow,
            SoundEvent::FishingBobberRetrieve,
            SoundEvent::FishingBobberSplash,
        ] {
            assert!(ev.spec().positional);
            assert!(!ev.spec().looping);
        }
    }

    /// Variations aléatoires d'instance reprises des appelants Vanilla
    /// (`SoundInstance.getVolume/Pitch`), pas inventées par le moteur.
    #[test]
    fn variations_vanilla_des_evenements() {
        // Explosion : `(1 + (rand − rand) × 0.2) × 0.7`.
        let explosion = SoundEvent::Explosion.spec();
        assert_eq!(explosion.volume, 4.0);
        assert_eq!(explosion.pitch_range, (0.56, 0.84));
        // Voix (`getVoicePitch`) : 1.0 ± 0.1.
        assert_eq!(SoundEvent::PlayerHurt.spec().pitch_range, (0.9, 1.1));
        // `Player.getHurtSound` → `DamageEffects.sound()` : chaque effet a sa
        // variante (volume 1.0, pitch voix 0.9..1.1, catégorie Players).
        for (effects, ev, name) in [
            (
                crate::entity::damage_source::DamageEffects::Hurt,
                SoundEvent::PlayerHurt,
                "entity.player.hurt",
            ),
            (
                crate::entity::damage_source::DamageEffects::Thorns,
                SoundEvent::ThornsHit,
                "enchant.thorns.hit",
            ),
            (
                crate::entity::damage_source::DamageEffects::Drowning,
                SoundEvent::PlayerHurtDrown,
                "entity.player.hurt_drown",
            ),
            (
                crate::entity::damage_source::DamageEffects::Burning,
                SoundEvent::PlayerHurtOnFire,
                "entity.player.hurt_on_fire",
            ),
            (
                crate::entity::damage_source::DamageEffects::Poking,
                SoundEvent::PlayerHurtSweetBerryBush,
                "entity.player.hurt_sweet_berry_bush",
            ),
            (
                crate::entity::damage_source::DamageEffects::Freezing,
                SoundEvent::PlayerHurtFreeze,
                "entity.player.hurt_freeze",
            ),
        ] {
            assert_eq!(player_hurt_sound(effects), ev);
            let spec = ev.spec();
            assert_eq!(spec.name.0, name, "{ev:?}");
            assert_eq!(spec.category, SoundCategory::Player);
            assert_eq!(spec.volume, 1.0);
            assert_eq!(spec.pitch_range, (0.9, 1.1));
        }
        assert_eq!(SoundEvent::ItemEat.spec().pitch_range, (0.8, 1.2));
        assert_eq!(SoundEvent::MobHurt.spec().pitch_range, (0.9, 1.1));
        // Portes / coffres / trappes : `rand × 0.1 + 0.9`.
        for ev in [
            SoundEvent::ChestOpen,
            SoundEvent::ChestClose,
            SoundEvent::WoodenDoorOpen,
            SoundEvent::IronDoorOpen,
            SoundEvent::WoodenTrapdoorOpen,
            SoundEvent::IronTrapdoorClose,
            SoundEvent::FenceGateOpen,
            SoundEvent::BarrelOpen,
            SoundEvent::EnderChestOpen,
            SoundEvent::EnderChestClose,
            SoundEvent::ShulkerBoxOpen,
            SoundEvent::ShulkerBoxClose,
            SoundEvent::EnchantmentTableUse,
        ] {
            assert_eq!(ev.spec().pitch_range, (0.9, 1.0), "{ev:?}");
        }
        // Ramassages : `(rand − rand)` autour de 2.0 (borné à 2.0) / 0.9.
        assert_eq!(SoundEvent::ItemPickup.spec().pitch_range, (0.6, 3.4));
        assert_eq!(SoundEvent::XpPickup.spec().pitch_range, (0.55, 1.25));
        // Éclaboussures / nage : `1.0 + (rand − rand) × 0.4`.
        for ev in [
            SoundEvent::Splash,
            SoundEvent::HeavySplash,
            SoundEvent::Swim,
        ] {
            assert_eq!(ev.spec().pitch_range, (0.6, 1.4), "{ev:?}");
        }
        // Éclairage : tonnerre 0.8..1.0, impact 0.5..0.7.
        assert_eq!(SoundEvent::WeatherThunder.spec().pitch_range, (0.8, 1.0));
        assert_eq!(SoundEvent::LightningImpact.spec().pitch_range, (0.5, 0.7));
        // Piston / levier : valeurs exactes des blocs.
        assert_eq!(SoundEvent::PistonExtend.spec().pitch_range, (0.6, 0.85));
        assert_eq!(SoundEvent::PistonRetract.spec().pitch_range, (0.6, 0.75));
        assert_eq!(SoundEvent::LeverClick.spec().pitch, 0.6);
        assert_eq!(SoundEvent::LeverClickOff.spec().pitch, 0.5);
    }

    /// Catégories `SoundSource` des événements sensibles (Vanilla 1.20.1).
    #[test]
    fn categories_vanilla() {
        assert_eq!(
            SoundEvent::ArrowHit.spec().category,
            SoundCategory::Neutral,
            "AbstractArrow.getSoundSource() = NEUTRAL"
        );
        assert_eq!(
            SoundEvent::MobHurt.spec().category,
            SoundCategory::Neutral
        );
        assert_eq!(
            SoundEvent::MobDeath.spec().category,
            SoundCategory::Neutral
        );
        assert_eq!(SoundEvent::Explosion.spec().category, SoundCategory::Blocks);
        assert_eq!(SoundEvent::UiToastIn.spec().category, SoundCategory::Master);
        assert!(!SoundEvent::UiToastIn.spec().positional);
        // Mobs : `Monster` → HOSTILE, animaux → NEUTRAL, golem → NEUTRAL.
        assert_eq!(
            mob_event("zombie", MobSoundAction::Ambient)
                .unwrap()
                .spec()
                .category,
            SoundCategory::Hostile
        );
        assert_eq!(
            mob_event("cow", MobSoundAction::Ambient)
                .unwrap()
                .spec()
                .category,
            SoundCategory::Neutral
        );
        assert_eq!(
            mob_event("iron_golem", MobSoundAction::Hurt)
                .unwrap()
                .spec()
                .category,
            SoundCategory::Neutral,
            "IronGolem n'est pas un Monster"
        );
        assert_eq!(
            mob_event("slime", MobSoundAction::Hurt)
                .unwrap()
                .spec()
                .category,
            SoundCategory::Neutral,
            "Slime extends Mob, pas Monster"
        );
    }

    /// Volumes `getSoundVolume()` des mobs et pas à 0.15 (sauf golem).
    #[test]
    fn volumes_des_mobs_vanilla() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        for (kind, action, volume) in [
            ("cow", MobSoundAction::Hurt, 0.4),
            ("wolf", MobSoundAction::Ambient, 0.4),
            ("horse", MobSoundAction::Hurt, 0.8),
            ("ghast", MobSoundAction::Ambient, 5.0),
            ("warden", MobSoundAction::Hurt, 4.0),
            ("enderdragon", MobSoundAction::Hurt, 5.0),
            ("zombie", MobSoundAction::Hurt, 1.0),
        ] {
            let spec = mob_event(kind, action).unwrap().spec();
            assert!(
                close(spec.volume, volume),
                "{kind} {:?} : volume {} != {volume}",
                action,
                spec.volume
            );
        }
        // `Entity.playStepSound` : `SoundType.volume × 0.15`.
        let zombie_step = mob_event("zombie", MobSoundAction::Step).unwrap().spec();
        assert!(close(zombie_step.volume, 0.15));
        assert_eq!(zombie_step.pitch_range, (1.0, 1.0));
        // `IronGolem.playStepSound` : 1.0.
        let golem_step = mob_event("iron_golem", MobSoundAction::Step)
            .unwrap()
            .spec();
        assert!(close(golem_step.volume, 1.0));
    }

    /// Portées d'atténuation : `max(volume, 1) × attenuation_distance`
    /// (`SoundEngine.play`).
    #[test]
    fn portees_des_sons_forts() {
        assert_eq!(SoundEvent::Explosion.spec().attenuation_distance, 16.0);
        assert_eq!(SoundEvent::Explosion.spec().volume, 4.0);
        assert_eq!(SoundEvent::JukeboxDisc("13").spec().volume, 4.0);
        assert_eq!(SoundEvent::BellUse.spec().volume, 24.0);
        assert_eq!(SoundEvent::PortalAmbient.spec().attenuation_distance, 10.0);
        // `SoundEngine.play` : `max(volume, 1) × 16`.
        let listener = crate::audio::Listener {
            pos: [0.0; 3],
            yaw: 0.0,
        };
        let far = crate::audio::spatial::spatial_gain_with(listener, [48.0, 0.0, 0.0], 4.0 * 16.0);
        assert!(
            (far.attenuation - 0.25).abs() < 1e-6,
            "explosion audible à 48 blocs : {}",
            far.attenuation
        );
        let beyond =
            crate::audio::spatial::spatial_gain_with(listener, [65.0, 0.0, 0.0], 4.0 * 16.0);
        assert!(beyond.is_inaudible());
    }

    /// Sons des interfaces de stations et du livre : volumes relatifs ou
    /// spatialisés exacts (`sounds.json` + appels `forUI`/`playSound`).
    #[test]
    fn sons_des_stations_et_du_livre() {
        // `SimpleSoundInstance.forUI(sound, 1.0F)` → volume 0.25 × entrée.
        for (ev, name, volume, files) in [
            (
                SoundEvent::UiLoomSelectPattern,
                "ui.loom.select_pattern",
                0.25,
                5,
            ),
            (
                SoundEvent::UiStonecutterSelectRecipe,
                "ui.stonecutter.select_recipe",
                0.25,
                1,
            ),
            (
                SoundEvent::BookPageTurn,
                "item.book.page_turn",
                0.5,
                3,
            ),
        ] {
            let spec = ev.spec();
            assert_eq!(spec.name.to_string(), name);
            assert_eq!(spec.category, SoundCategory::Master, "{name}");
            assert!(!spec.positional, "{name} relatif");
            assert!((spec.volume - volume).abs() < 1e-6, "{name} volume");
            assert_eq!(spec.files.len(), files, "{name} variantes");
        }
        // Résultats prélevés : `level.playSound(..., BLOCKS, 1.0, 1.0)`.
        for (ev, name, volume, files) in [
            (
                SoundEvent::UiLoomTakeResult,
                "ui.loom.take_result",
                0.5,
                2,
            ),
            (
                SoundEvent::UiStonecutterTakeResult,
                "ui.stonecutter.take_result",
                1.0,
                2,
            ),
            (
                SoundEvent::UiCartographyTableTakeResult,
                "ui.cartography_table.take_result",
                1.0,
                3,
            ),
        ] {
            let spec = ev.spec();
            assert_eq!(spec.name.to_string(), name);
            assert_eq!(spec.category, SoundCategory::Blocks, "{name}");
            assert!(spec.positional, "{name} spatialisé");
            assert!((spec.volume - volume).abs() < 1e-6, "{name} volume");
            assert_eq!(spec.files.len(), files, "{name} variantes");
        }
        let use_table = SoundEvent::EnchantmentTableUse.spec();
        assert_eq!(use_table.name.to_string(), "block.enchantment_table.use");
        assert_eq!(use_table.category, SoundCategory::Blocks);
        assert_eq!(use_table.pitch_range, (0.9, 1.0));
        let ender = SoundEvent::EnderChestOpen.spec();
        assert_eq!(ender.name.to_string(), "block.ender_chest.open");
        assert_eq!(ender.files, &["block/enderchest/open"]);
        assert_eq!(ender.volume, 0.5);
    }

    /// `SoundEngine.calculatePitch` borne le pitch final à `[0.5, 2.0]`.
    #[test]
    fn pitch_borne_comme_vanilla() {
        assert_eq!(crate::audio::clamp_pitch(0.1), 0.5);
        assert_eq!(crate::audio::clamp_pitch(3.4), 2.0);
        assert_eq!(crate::audio::clamp_pitch(1.2), 1.2);
    }
}
