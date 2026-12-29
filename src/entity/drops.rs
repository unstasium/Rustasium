// entity/drops.rs — Butin des mobs : tables **Vanilla Java 1.20.1**.
//
// Source : `minecraft_data_json/loot_tables/entities/<mob>.json` (Prismarine
// 1.20.1), converties en dur comme les tables de blocs de `app::gameplay` :
//   - un **pool** `rolls=1` à plusieurs entrées est un tirage **choix unique**
//     (entrées du même `pool`, sélection pondérée `weight`) ; un pool à une
//     entrée est un tirage indépendant (chance du pool) ;
//   - `set_count` (uniforme min..=max) donne `min`/`max` ; la chance du pool
//     vient de `random_chance(_with_looting)` (`chance + niveau × multiplicateur`
//     par `RandomChanceWithLootingCondition`) ;
//   - `looting_enchant` (`uniform(0,1)`, plafond éventuel) ajoute
//     `round(niveau × tirage)` via `LootingEnchantFunction` ; seules les
//     entrées qui le portent dans le JSON en bénéficient (les tables 1.20.1
//     n'en mettent pas sur le chat, les poissons crus, etc.) ;
//   - `killed_by_player` est conservé : l'appelant ne transmet le niveau
//     Looting que si le joueur a porté le coup mortel (`Mob::hurt_by_player`) ;
//     les pools qui portent `killed_by_player` dans le JSON sont ignorés quand
//     le contexte dit `killed_by_player = false` ;
//   - `count = uniform(-1..1)` (œil d'araignée, crâne de wither squelette,
//     charbon) vaut « 1/3 de 1 » ; `uniform(-2..1)` (magma cream) vaut
//     « 1/4 de 1 », puis `looting_enchant` s'ajoute au compte borné ;
//   - `furnace_smelt` (entité en feu) : viandes/poissons crus → cuits,
//     pomme de terre → pomme de terre cuite (contexte `on_fire`) ;
//   - contexte de mort ([`MobDeathContext`], variante
//     [`roll_mob_drops_with_context`]) : entité tueuse (`#minecraft:skeletons`
//     des disques de creeper, creeper chargé), source de dégâts
//     (`damage_source_properties` : `is_lightning` → bol de la tortue ;
//     `source_entity` grenouille + variante → froglight du magma cube),
//     conditions de la victime (`type_specific` slime : taille 1 pour la
//     slimeball, taille ≥ 2 pour la magma cream ; mouton : couleur + tonte) ;
//   - `minecraft:tag` (disques de creeper, 12 entrées) et
//     `minecraft:loot_table` (`gameplay/fishing/fish` des gardiens 2,5 % +
//     Looting) sont dépliés dans le code ; la tête de creeper lâchée par un
//     creeper chargé (`Creeper.dropCustomDeathLoot`) est portée par le
//     contexte (`DeathKiller::ChargedCreeper`) ;
//   - laine du mouton : `entities/sheep/<couleur>.json` (1 laine de la
//     couleur, 0 si tondu) + `entities/sheep.json` (mouton cru 1-2) ;
//   - `set_potion` (`minecraft:slowness`) de la flèche empoisonnée du Stray
//     (`entities/stray.json`, pool 2 `killed_by_player`) : porté par
//     [`DropStack::potion`] (identifiant court de registre, ex. `slowness`) ;
//   - `Creeper.droppedSkulls` : compteur volatil (non sauvegardé, comme
//     Vanilla) porté par [`CreeperSkullDrops`] (tests/API `Cell`) et par
//     [`SharedCreeperSkulls`] (compteur atomique partagé `Arc`, câblé par
//     `app::mobs` pour l'explosion d'un creeper chargé) via
//     [`MobDeathContext::charged_creeper_skulls`] /
//     [`MobDeathContext::shared_creeper_skulls`] : un creeper chargé
//     (`canDropMobsSkull() = isPowered() && droppedSkulls < 1`) ne lâche
//     qu'une seule tête de creeper, puis `increaseDroppedSkulls()` ;
//   - écarts restants documentés : les balises de dégâts autres que
//     `is_lightning` ne sont pas utilisées par les tables d'entités 1.20.1
//     (`is_fire`/`is_projectile`/`is_explosion` exposés dans
//     [`DamageSourceInfo`] pour les extensions) ;
//   - côté `app::mobs`, le tueur identifié vient des API
//     `Mob::hurt_from_mob`/`hurt_from_mob_projectile`/`hurt_from_frog`/
//     `hurt_from_charged_creeper` ; le coup de langue de la grenouille
//     (`ShootTongue` → `pending_mob_attack`) est appliqué via
//     `Mob::hurt_from_frog` avec la variante de la grenouille (froglights) ;
//     les flèches mob→mob vers une cible mob du `targetSelector` passent par
//     `hurt_from_mob_projectile_entity` (killer + `lastHurtByMob`) ; les disques
//     « squelette » ont le même chemin que les froglights ; `Mob::hurt_by_player`
//     est borné par `Mob::hurt_by_player_time` (`lastHurtByPlayerTime`, 100
//     ticks décomptés dans `Mob::tick`) comme Vanilla pour `killed_by_player`.
//
// Les wrappers historiques [`roll_mob_drops`] et
// [`roll_mob_drops_with_looting`] utilisent [`MobDeathContext::default()`]
// (conditions permissives : `killed_by_player = true`, laine blanche non
// tondue, slime de taille 1, pas de source de dégâts) pour ne pas casser les
// appelants existants ; `app::mobs` construit le contexte réel à la mort.
//
// Le rendu au sol réutilise la règle du moteur (`app::item_render_block`)
// complétée par des **équivalents visuels documentés** pour les items de mobs
// sans bloc proche (viandes, cuir, œil…) : le ramassage crédite le bloc
// équivalent, comme les drops de blocs (le moteur n'a pas d'items purs).
//
// Les tables **vides** (`&[]`) sont les mobs sans butin au sol en Vanilla
// (allay, axolotl, bat… ; l'Ender Dragon et le Wither déposent leur butin via
// du code, hors table : l'œuf et l'étoile du Nether sont émis par
// `entity::boss::BossEvent::DropItem` et consommés par `app::mobs`).

use crate::minecraft_data;
use crate::render::entity::variants::SheepColor;

use super::registry::MobKind;
use super::{rand01, rand_int};

/// Entrée de table : (nom d'item, chance du pool, min, max, pool, poids).
///
/// Les entrées d'un **même pool** sont tirées ensemble (`rolls=1` Vanilla) :
/// le pool passe avec `chance`, puis une entrée est choisie au poids.
pub struct MobDrop {
    pub item: &'static str,
    pub chance: f32,
    pub min: u32,
    pub max: u32,
    /// Identifiant du pool (`rolls=1` : choix unique entre ses entrées).
    pub pool: u8,
    /// Poids du choix dans le pool (`weight` Vanilla, 1 par défaut).
    pub weight: u32,
    /// Entrée portant `looting_enchant` dans la table Vanilla.
    pub looting_count: bool,
    /// Plafond de `looting_enchant` (`limit`, 0 = aucun).
    pub looting_count_limit: u32,
    /// Multiplicateur de `random_chance_with_looting` (`0` si absent).
    pub looting_chance_multiplier: f32,
}

/// Un drop résolu : id d'item (`items.json`), id de bloc pour le rendu au sol
/// et le ramassage, quantité.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropStack {
    pub item_id: u16,
    pub block_id: u16,
    pub count: u32,
    /// `Potion` (`set_potion`, ex. `slowness` sur la flèche empoisonnée du
    /// Stray) : identifiant court de registre (`ItemMeta.potion`), `None` si
    /// aucune potion.
    pub potion: Option<&'static str>,
}

/// État volatil `Creeper.droppedSkulls` (`Creeper.java:52, 250-256`).
///
/// Non sauvegardé en NBT par Vanilla (`Creeper.addAdditionalSaveData`
/// n'écrit que `powered`, `Fuse`, `ExplosionRadius`, `ignited`) : le compteur
/// vit sur l'instance du creeper tueur. `can_drop_mobs_skull()` correspond à
/// `isPowered() && droppedSkulls < 1` pour un creeper chargé (le contexte de
/// mort ne porte `DeathKiller::ChargedCreeper` que dans ce cas).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CreeperSkullDrops {
    dropped_skulls: u8,
}

impl CreeperSkullDrops {
    pub fn new() -> Self {
        Self::default()
    }

    /// `Creeper.getDroppedSkulls()` / valeur du compteur.
    pub fn dropped_skulls(self) -> u8 {
        self.dropped_skulls
    }

    /// `Creeper.canDropMobsSkull()` pour un creeper chargé :
    /// `isPowered() && droppedSkulls < 1`.
    pub fn can_drop_mobs_skull(self) -> bool {
        self.dropped_skulls < 1
    }

    /// `Creeper.increaseDroppedSkulls()` (`++droppedSkulls`).
    pub fn increase_dropped_skulls(&mut self) {
        self.dropped_skulls = self.dropped_skulls.saturating_add(1);
    }
}

/// Variante **partagée entre threads** de `CreeperSkullDrops` pour le creeper
/// chargé qui explose : tous les dégâts d'une même explosion référencent le
/// même compteur (`Arc<SharedCreeperSkulls>`), si bien qu'une seule tête de
/// creeper tombe pour l'ensemble des victimes (`Creeper.droppedSkulls`).
#[derive(Debug, Default)]
pub struct SharedCreeperSkulls {
    dropped_skulls: std::sync::atomic::AtomicU8,
}

impl PartialEq for SharedCreeperSkulls {
    fn eq(&self, other: &Self) -> bool {
        self.dropped_skulls() == other.dropped_skulls()
    }
}

impl SharedCreeperSkulls {
    pub const fn new() -> Self {
        Self {
            dropped_skulls: std::sync::atomic::AtomicU8::new(0),
        }
    }

    pub fn dropped_skulls(&self) -> u8 {
        self.dropped_skulls.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `Creeper.canDropMobsSkull()` (`isPowered() && droppedSkulls < 1`).
    pub fn can_drop_mobs_skull(&self) -> bool {
        self.dropped_skulls() < 1
    }

    /// `Creeper.increaseDroppedSkulls()` (`++droppedSkulls`).
    pub fn increase_dropped_skulls(&self) {
        self.dropped_skulls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Revendique l'unique tête (`canDropMobsSkull` + `increaseDroppedSkulls`
    /// atomiques) : vrai une seule fois par creeper chargé.
    pub fn try_claim_skull(&self) -> bool {
        self.dropped_skulls
            .compare_exchange(
                0,
                1,
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    }
}

/// Chance du tirage rare du zombie (Vanilla 1.20.1 : pool unique 2,5 %).
pub const ZOMBIE_RARE_CHANCE: f32 = 0.025;
/// Objets rares du zombie (un seul tiré uniformément si le pool passe).
pub const ZOMBIE_RARE_ITEMS: [&str; 3] = ["iron_ingot", "carrot", "potato"];

/// Chance de l'œil d'araignée (Vanilla : 1/3).
pub const SPIDER_EYE_CHANCE: f32 = 1.0 / 3.0;

/// Tag `minecraft:creeper_drop_music_discs` (vanilla/item_tags.json 1.20.1) :
/// disques tirés au hasard quand un creeper est tué par un squelette/stray/
/// wither squelette (`entities/creeper.json`, condition `killer` type
/// `#minecraft:skeletons`).
pub const CREEPER_DROP_MUSIC_DISCS: [&str; 12] = [
    "music_disc_13",
    "music_disc_cat",
    "music_disc_blocks",
    "music_disc_chirp",
    "music_disc_far",
    "music_disc_mall",
    "music_disc_mellohi",
    "music_disc_stal",
    "music_disc_strad",
    "music_disc_ward",
    "music_disc_11",
    "music_disc_wait",
];

/// Table `gameplay/fishing/fish` (poids Vanilla 60/25/2/13, total 100) —
/// sous-table `minecraft:loot_table` des pools rares de Guardian/ElderGuardian.
pub const FISHING_FISH_TABLE: [(&str, u32); 4] = [
    ("cod", 60),
    ("salmon", 25),
    ("tropical_fish", 2),
    ("pufferfish", 13),
];

/// Gardiens : pool `minecraft:loot_table` (poisson) conditionné par
/// `killed_by_player` puis `random_chance_with_looting` 0,025 + 0,01 × niveau.
pub const GUARDIAN_FISH_CHANCE: f32 = 0.025;
pub const GUARDIAN_FISH_LOOTING_MULTIPLIER: f32 = 0.01;

/// `FrogVariant` (FrogVariant.java 1.20.1) : variante de la grenouille tueuse
/// requise par `damage_source_properties.source_entity.type_specific`
/// (`entities/magma_cube.json` → froglight).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrogVariant {
    #[default]
    Temperate,
    Cold,
    Warm,
}

impl FrogVariant {
    /// Nom Vanilla (`minecraft:temperate`, `minecraft:cold`, `minecraft:warm`).
    pub fn name(self) -> &'static str {
        match self {
            FrogVariant::Temperate => "temperate",
            FrogVariant::Cold => "cold",
            FrogVariant::Warm => "warm",
        }
    }

    /// Depuis un nom court ou complet (`warm` / `minecraft:warm`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "temperate" => Some(FrogVariant::Temperate),
            "cold" => Some(FrogVariant::Cold),
            "warm" => Some(FrogVariant::Warm),
            _ => None,
        }
    }

    /// Froglight lâchée par un magma cube tué par cette variante
    /// (`entities/magma_cube.json`, entrées 1 à 3).
    pub fn froglight(self) -> &'static str {
        match self {
            FrogVariant::Warm => "pearlescent_froglight",
            FrogVariant::Cold => "verdant_froglight",
            FrogVariant::Temperate => "ochre_froglight",
        }
    }
}

/// Entité tueuse (`DamageSource.getEntity()`, paramètre de butin `killer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathKiller {
    Player,
    Mob(MobKind),
    /// Grenouille avec sa variante (`type_specific` frog).
    Frog(FrogVariant),
    /// Creeper chargé (`Creeper.isPowered()`, `dropCustomDeathLoot`).
    ChargedCreeper,
    Other,
}

impl DeathKiller {
    /// Tag `#minecraft:skeletons` (EntityTypeTagsProvider : skeleton, stray,
    /// wither_skeleton).
    pub fn is_skeleton_tag(self) -> bool {
        matches!(
            self,
            DeathKiller::Mob(MobKind::Skeleton | MobKind::Stray | MobKind::WitherSkeleton)
        )
    }

    /// Source `type: minecraft:frog` (avec ou sans variante).
    pub fn is_frog(self) -> bool {
        matches!(self, DeathKiller::Frog(_) | DeathKiller::Mob(MobKind::Frog))
    }

    /// Variante de grenouille connue (`type_specific` frog variant).
    pub fn frog_variant(self) -> Option<FrogVariant> {
        match self {
            DeathKiller::Frog(variant) => Some(variant),
            _ => None,
        }
    }
}

/// Balises de la source de dégâts (`DamageSourcePredicate.tags`) utiles aux
/// tables d'entités. Seule `is_lightning` est référencée par les JSON 1.20.1
/// (tortue), les autres sont exposées pour les extensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageSourceInfo {
    pub is_lightning: bool,
    pub is_fire: bool,
    pub is_projectile: bool,
    pub is_explosion: bool,
}

/// Contexte de mort d'un mob transmis au tirage de butin :
/// `killed_by_player` (`LAST_DAMAGE_PLAYER`), entité tueuse (`killer`), source
/// de dégâts, outil/arme du tueur, état de la victime (taille de slime,
/// laine/couleur du mouton, brûlure `furnace_smelt`).
#[derive(Clone, Copy, Debug)]
pub struct MobDeathContext<'a> {
    pub killed_by_player: bool,
    pub killer: Option<DeathKiller>,
    pub damage: DamageSourceInfo,
    /// Item tenu par le tueur (`EntityPredicate.equipment.mainhand` / arme) —
    /// non utilisé par les tables d'entités 1.20.1 mais porté par le contexte.
    pub weapon: Option<&'a str>,
    /// Taille de la victime slime/magma cube (`Slime.getSize`, 1/2/4…).
    pub slime_size: i32,
    /// Couleur de laine (`Sheep.getColor`, blanc par défaut).
    pub sheep_color: SheepColor,
    /// Mouton tondu (`Sheep.isSheared`).
    pub sheep_sheared: bool,
    /// Victime en feu (`Entity.isOnFire`) → `entity_properties.flags.is_on_fire`.
    pub on_fire: bool,
    /// Compteur `droppedSkulls` du creeper chargé tueur (`Creeper.droppedSkulls`),
    /// partagé par `Cell` entre ses différentes mises à mort. `None` = compteur
    /// non branché (le premier crâne est accordé, comme un compteur à zéro).
    pub charged_creeper_skulls: Option<&'a std::cell::Cell<CreeperSkullDrops>>,
    /// Compteur `droppedSkulls` partagé du creeper chargé tueur (explosion
    /// câblée par `app::mobs`) : prioritaire sur `charged_creeper_skulls`.
    pub shared_creeper_skulls: Option<&'a SharedCreeperSkulls>,
}

impl<'a> Default for MobDeathContext<'a> {
    /// Contexte permissif des wrappers historiques : `killed_by_player = true`
    /// (les pools rares restent tirés), slime taille 1, mouton blanc non tondu,
    /// pas de source de dégâts ni de tueur identifié.
    fn default() -> Self {
        Self {
            killed_by_player: true,
            killer: None,
            damage: DamageSourceInfo::default(),
            weapon: None,
            slime_size: 1,
            sheep_color: SheepColor::White,
            sheep_sheared: false,
            on_fire: false,
            charged_creeper_skulls: None,
            shared_creeper_skulls: None,
        }
    }
}

impl<'a> MobDeathContext<'a> {
    pub fn player() -> Self {
        Self {
            killed_by_player: true,
            killer: Some(DeathKiller::Player),
            ..Self::default()
        }
    }

    pub fn mob_killer(kind: MobKind) -> Self {
        Self {
            killed_by_player: false,
            killer: Some(DeathKiller::Mob(kind)),
            ..Self::default()
        }
    }

    pub fn frog_killer(variant: FrogVariant) -> Self {
        Self {
            killed_by_player: false,
            killer: Some(DeathKiller::Frog(variant)),
            ..Self::default()
        }
    }

    pub fn charged_creeper_killer() -> Self {
        Self {
            killed_by_player: false,
            killer: Some(DeathKiller::ChargedCreeper),
            ..Self::default()
        }
    }

    /// Creeper chargé tueur avec son compteur `droppedSkulls` partagé
    /// (`Cell<CreeperSkullDrops>`) : une seule tête par creeper chargé.
    pub fn charged_creeper_killer_with_skulls(
        skulls: &'a std::cell::Cell<CreeperSkullDrops>,
    ) -> Self {
        Self {
            killed_by_player: false,
            killer: Some(DeathKiller::ChargedCreeper),
            charged_creeper_skulls: Some(skulls),
            ..Self::default()
        }
    }

    pub fn with_charged_creeper_skulls(
        mut self,
        skulls: &'a std::cell::Cell<CreeperSkullDrops>,
    ) -> Self {
        self.charged_creeper_skulls = Some(skulls);
        self
    }

    /// Creeper chargé tueur avec compteur partagé (`Arc<SharedCreeperSkulls>`).
    pub fn with_shared_creeper_skulls(
        mut self,
        skulls: &'a SharedCreeperSkulls,
    ) -> Self {
        self.shared_creeper_skulls = Some(skulls);
        self
    }

    pub fn with_killed_by_player(mut self, killed_by_player: bool) -> Self {
        self.killed_by_player = killed_by_player;
        self
    }

    pub fn with_killer(mut self, killer: Option<DeathKiller>) -> Self {
        self.killer = killer;
        self
    }

    pub fn with_damage(mut self, damage: DamageSourceInfo) -> Self {
        self.damage = damage;
        self
    }

    pub fn with_lightning(mut self) -> Self {
        self.damage.is_lightning = true;
        self
    }

    pub fn with_weapon(mut self, weapon: &'a str) -> Self {
        self.weapon = Some(weapon);
        self
    }

    pub fn with_slime_size(mut self, size: i32) -> Self {
        self.slime_size = size;
        self
    }

    pub fn with_sheep(mut self, color: SheepColor, sheared: bool) -> Self {
        self.sheep_color = color;
        self.sheep_sheared = sheared;
        self
    }

    pub fn on_fire(mut self) -> Self {
        self.on_fire = true;
        self
    }
}

/// Table de butin d'un mob (`minecraft:entities/<mob>`, cf. doc de module).
pub fn drop_table(kind: MobKind) -> &'static [MobDrop] {
    match kind {
        MobKind::Allay => &[],   // entities/allay.json : aucun butin au sol.
        MobKind::Axolotl => &[], // entities/axolotl.json : aucun butin au sol.
        MobKind::Bat => &[],     // entities/bat.json : aucun butin au sol.
        MobKind::Bee => &[],     // entities/bee.json : aucun butin au sol.
        MobKind::Blaze => &[MobDrop {
            item: "blaze_rod",
            chance: 1.0,
            min: 0,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Camel => &[], // entities/camel.json : aucun butin au sol.
        MobKind::Cat => &[MobDrop {
            item: "string",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::CaveSpider => &[
            MobDrop {
                item: "string",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "spider_eye",
                chance: 0.333333,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Chicken => &[
            MobDrop {
                item: "feather",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "chicken",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Cod => &[
            MobDrop {
                item: "cod",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone_meal",
                chance: 0.05,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Cow => &[
            MobDrop {
                item: "leather",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "beef",
                chance: 1.0,
                min: 1,
                max: 3,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        // Creeper : poudre 0-2 ; pool conditionnel disques (killer
        // `#minecraft:skeletons`) et tête (creeper chargé) via le contexte.
        MobKind::Creeper => &[MobDrop {
            item: "gunpowder",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Dolphin => &[MobDrop {
            item: "cod",
            chance: 1.0,
            min: 0,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Donkey => &[MobDrop {
            item: "leather",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Drowned => &[
            MobDrop {
                item: "rotten_flesh",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "copper_ingot",
                chance: 0.11,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.02,
            },
        ],
        // ElderGuardian : wet_sponge conditionné `killed_by_player` (pool 2) ;
        // sous-table `gameplay/fishing/fish` conditionnée `killed_by_player`
        // + 2,5 %/Looting (hook après pool 2) ; armure de marée 1/5 (pool 3).
        MobKind::ElderGuardian => &[
            MobDrop {
                item: "prismarine_shard",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "cod",
                chance: 0.833333,
                min: 1,
                max: 1,
                pool: 1,
                weight: 3,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "prismarine_crystals",
                chance: 0.833333,
                min: 1,
                max: 1,
                pool: 1,
                weight: 2,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "wet_sponge",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 2,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "tide_armor_trim_smithing_template",
                chance: 0.2,
                min: 1,
                max: 1,
                pool: 3,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::EnderDragon => &[], // entities/ender_dragon.json : aucun butin au sol.
        MobKind::Enderman => &[MobDrop {
            item: "ender_pearl",
            chance: 1.0,
            min: 0,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Endermite => &[], // entities/endermite.json : aucun butin au sol.
        MobKind::Evoker => &[
            MobDrop {
                item: "totem_of_undying",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "emerald",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Fox => &[],  // entities/fox.json : aucun butin au sol.
        MobKind::Frog => &[], // entities/frog.json : aucun butin au sol.
        MobKind::Ghast => &[
            MobDrop {
                item: "ghast_tear",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "gunpowder",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Giant => &[], // entities/giant.json : aucun butin au sol.
        MobKind::GlowSquid => &[MobDrop {
            item: "glow_ink_sac",
            chance: 1.0,
            min: 1,
            max: 3,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Goat => &[], // entities/goat.json : aucun butin au sol.
        // Guardian : sous-table `gameplay/fishing/fish` conditionnée
        // `killed_by_player` + 2,5 %/Looting (hook après pool 1).
        MobKind::Guardian => &[
            MobDrop {
                item: "prismarine_shard",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "cod",
                chance: 0.8,
                min: 1,
                max: 1,
                pool: 1,
                weight: 2,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "prismarine_crystals",
                chance: 0.8,
                min: 1,
                max: 1,
                pool: 1,
                weight: 2,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Hoglin => &[
            MobDrop {
                item: "porkchop",
                chance: 1.0,
                min: 2,
                max: 4,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "leather",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Horse => &[MobDrop {
            item: "leather",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Husk => &[
            MobDrop {
                item: "rotten_flesh",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "iron_ingot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "carrot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "potato",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
        ],
        MobKind::Illusioner => &[], // entities/illusioner.json : aucun butin au sol.
        MobKind::IronGolem => &[
            MobDrop {
                item: "poppy",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "iron_ingot",
                chance: 1.0,
                min: 3,
                max: 5,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Llama => &[MobDrop {
            item: "leather",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        // MagmaCube : entrée magma_cream `inverted(frog)` + taille ≥ 2 :
        // `set_count uniform(-2..1)` → 0 (3/4) ou 1 (1/4), puis looting ;
        // froglight (variante de grenouille) et repli par taille gérés par
        // `roll_magma_cube_drops`.
        MobKind::MagmaCube => &[MobDrop {
            item: "magma_cream",
            chance: 0.25,
            min: 1,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Mooshroom => &[
            MobDrop {
                item: "leather",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "beef",
                chance: 1.0,
                min: 1,
                max: 3,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Mule => &[MobDrop {
            item: "leather",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Ocelot => &[], // entities/ocelot.json : aucun butin au sol.
        MobKind::Panda => &[MobDrop {
            item: "bamboo",
            chance: 1.0,
            min: 1,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Parrot => &[MobDrop {
            item: "feather",
            chance: 1.0,
            min: 1,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Phantom => &[MobDrop {
            item: "phantom_membrane",
            chance: 1.0,
            min: 0,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Pig => &[MobDrop {
            item: "porkchop",
            chance: 1.0,
            min: 1,
            max: 3,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Piglin => &[], // entities/piglin.json : aucun butin au sol.
        MobKind::PiglinBrute => &[], // entities/piglin_brute.json : aucun butin au sol.
        MobKind::Pillager => &[], // entities/pillager.json : aucun butin au sol.
        MobKind::PolarBear => &[
            MobDrop {
                item: "cod",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 3,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "salmon",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Pufferfish => &[
            MobDrop {
                item: "pufferfish",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone_meal",
                chance: 0.05,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Rabbit => &[
            MobDrop {
                item: "rabbit_hide",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "rabbit",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "rabbit_foot",
                chance: 0.1,
                min: 1,
                max: 1,
                pool: 2,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.03,
            },
        ],
        MobKind::Ravager => &[MobDrop {
            item: "saddle",
            chance: 1.0,
            min: 1,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Salmon => &[
            MobDrop {
                item: "salmon",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone_meal",
                chance: 0.05,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        // Sheep : laine = entities/sheep/<couleur>.json (1 laine de la couleur,
        // aucune si tondu) ; viande = entities/sheep.json (1-2, cuite si en
        // feu). La couleur/tonte viennent du contexte de mort.
        MobKind::Sheep => &[
            MobDrop {
                item: "white_wool",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "mutton",
                chance: 1.0,
                min: 1,
                max: 2,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Shulker => &[MobDrop {
            item: "shulker_shell",
            chance: 0.5,
            min: 1,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0625,
        }],
        MobKind::Silverfish => &[], // entities/silverfish.json : aucun butin au sol.
        MobKind::Skeleton => &[
            MobDrop {
                item: "arrow",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::SkeletonHorse => &[MobDrop {
            item: "bone",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        // Slime : entities/slime.json, pool `size == 1` uniquement : 1 slimeball
        // si tué par une grenouille, sinon 0-2 + looting. Les gros slimes ne
        // droppent rien et se divisent à la mort (`roll_slime_drops`).
        MobKind::Slime => &[MobDrop {
            item: "slime_ball",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Sniffer => &[], // entities/sniffer.json : aucun butin au sol.
        MobKind::SnowGolem => &[MobDrop {
            item: "snowball",
            chance: 1.0,
            min: 0,
            max: 15,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Spider => &[
            MobDrop {
                item: "string",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "spider_eye",
                chance: 0.333333,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Squid => &[MobDrop {
            item: "ink_sac",
            chance: 1.0,
            min: 1,
            max: 3,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Stray => &[
            MobDrop {
                item: "arrow",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "tipped_arrow",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 2,
                weight: 1,
                looting_count: true,
                looting_count_limit: 1,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Strider => &[MobDrop {
            item: "string",
            chance: 1.0,
            min: 2,
            max: 5,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Tadpole => &[], // entities/tadpole.json : aucun butin au sol.
        MobKind::TraderLlama => &[MobDrop {
            item: "leather",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::TropicalFish => &[
            MobDrop {
                item: "tropical_fish",
                chance: 1.0,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone_meal",
                chance: 0.05,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        // Turtle : seagrass 0-2 + looting ; bol 1 si la source est un éclair
        // (`damage_source_properties` tag `minecraft:is_lightning`, hook
        // après le pool 0).
        MobKind::Turtle => &[MobDrop {
            item: "seagrass",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 3,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Vex => &[],      // entities/vex.json : aucun butin au sol.
        MobKind::Villager => &[], // entities/villager.json : aucun butin au sol.
        MobKind::Vindicator => &[MobDrop {
            item: "emerald",
            chance: 1.0,
            min: 0,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::WanderingTrader => &[], // entities/wandering_trader.json : aucun butin au sol.
        MobKind::Warden => &[MobDrop {
            item: "sculk_catalyst",
            chance: 1.0,
            min: 1,
            max: 1,
            pool: 0,
            weight: 1,
            looting_count: false,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Witch => &[
            MobDrop {
                item: "glowstone_dust",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "sugar",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "redstone",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "spider_eye",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "glass_bottle",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "gunpowder",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "stick",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 2,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
        ],
        MobKind::Wither => &[], // entities/wither.json : aucun butin au sol.
        MobKind::WitherSkeleton => &[
            MobDrop {
                item: "coal",
                chance: 0.333333,
                min: 1,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "bone",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "wither_skeleton_skull",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 2,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
        ],
        MobKind::Wolf => &[], // entities/wolf.json : aucun butin au sol.
        MobKind::Zoglin => &[MobDrop {
            item: "rotten_flesh",
            chance: 1.0,
            min: 1,
            max: 3,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::Zombie => &[
            MobDrop {
                item: "rotten_flesh",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "iron_ingot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "carrot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "potato",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
        ],
        MobKind::ZombieHorse => &[MobDrop {
            item: "rotten_flesh",
            chance: 1.0,
            min: 0,
            max: 2,
            pool: 0,
            weight: 1,
            looting_count: true,
            looting_count_limit: 0,
            looting_chance_multiplier: 0.0,
        }],
        MobKind::ZombieVillager => &[
            MobDrop {
                item: "rotten_flesh",
                chance: 1.0,
                min: 0,
                max: 2,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "iron_ingot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "carrot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
            MobDrop {
                item: "potato",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
        ],
        MobKind::ZombifiedPiglin => &[
            MobDrop {
                item: "rotten_flesh",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 0,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "gold_nugget",
                chance: 1.0,
                min: 0,
                max: 1,
                pool: 1,
                weight: 1,
                looting_count: true,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.0,
            },
            MobDrop {
                item: "gold_ingot",
                chance: 0.025,
                min: 1,
                max: 1,
                pool: 2,
                weight: 1,
                looting_count: false,
                looting_count_limit: 0,
                looting_chance_multiplier: 0.01,
            },
        ],
    }
}

/// Résout le butin d'un mob avec le PRNG xorshift du moteur (déterministe),
/// sans Looting (`niveau = 0`, aucun tirage supplémentaire). Contexte par
/// défaut permissif (cf. [`MobDeathContext::default`]).
pub fn roll_mob_drops(kind: MobKind, rng: &mut u32) -> Vec<DropStack> {
    roll_mob_drops_with_looting(kind, 0, rng)
}

/// Résout le butin d'un mob avec Looting (`LootingEnchantFunction` et
/// `RandomChanceWithLootingCondition`). Le niveau vient de l'item tenu par le
/// joueur au moment de la mort (0 si la mise à mort n'est pas créditée au
/// joueur, cf. `LivingEntity.dropAllDeathLoot`). Wrapper historique :
/// contexte [`MobDeathContext::default`].
pub fn roll_mob_drops_with_looting(
    kind: MobKind,
    looting: i32,
    rng: &mut u32,
) -> Vec<DropStack> {
    roll_mob_drops_with_context(kind, looting, &MobDeathContext::default(), rng)
}

/// Résout le butin d'un mob avec le contexte de mort réel : conditions
/// `killed_by_player`, `entity_properties`/`damage_source_properties`,
/// sous-table `gameplay/fishing/fish`, disques de creeper, taille des slimes,
/// laine/tonte du mouton et `furnace_smelt` (victime en feu).
pub fn roll_mob_drops_with_context(
    kind: MobKind,
    looting: i32,
    ctx: &MobDeathContext<'_>,
    rng: &mut u32,
) -> Vec<DropStack> {
    // `dropAllDeathLoot` ne lit le Looting que si le tueur est un joueur :
    // sans `LAST_DAMAGE_PLAYER` (`killed_by_player`), le niveau est nul.
    let looting = if ctx.killed_by_player { looting.max(0) } else { 0 };
    match kind {
        MobKind::Slime => return roll_slime_drops(looting, ctx, rng),
        MobKind::MagmaCube => return roll_magma_cube_drops(looting, ctx, rng),
        _ => {}
    }
    let table = drop_table(kind);
    let mut out = Vec::new();
    let mut i = 0;
    while i < table.len() {
        // Un pool = entrées contiguës de même identifiant.
        let pool = table[i].pool;
        let first = i;
        while i < table.len() && table[i].pool == pool {
            i += 1;
        }
        let entries = &table[first..i];
        let mut skip_pool = pool_requires_player_kill(kind, pool) && !ctx.killed_by_player;
        // Mouton tondu : `Sheep.getDefaultLootTable` renvoie `entities/sheep`
        // (pas de pool laine).
        if kind == MobKind::Sheep && pool == 0 && ctx.sheep_sheared {
            skip_pool = true;
        }
        if !skip_pool {
            let chance = crate::entity::enchant_effects::looting_chance_multiplier(
                entries[0].chance,
                looting,
                entries[0].looting_chance_multiplier,
            );
            if rand01(rng) < chance {
                // Choix pondéré (`weight` Vanilla) — une seule entrée par pool.
                let total: u32 = entries.iter().map(|e| e.weight).sum();
                let mut roll = rand_int(rng, total);
                let mut chosen = &entries[entries.len() - 1];
                for e in entries {
                    if roll < e.weight {
                        chosen = e;
                        break;
                    }
                    roll -= e.weight;
                }
                let item = if kind == MobKind::Sheep && pool == 0 {
                    ctx.sheep_color.wool_name()
                } else {
                    chosen.item
                };
                let before = out.len();
                push_item(
                    &mut out,
                    item,
                    chosen.min,
                    chosen.max,
                    chosen.looting_count,
                    chosen.looting_count_limit,
                    looting,
                    ctx.on_fire,
                    rng,
                );
                // `SetPotionFunction` (`entities/stray.json`, pool 2) :
                // `tipped_arrow` porte `Potion: "minecraft:slowness"`.
                if kind == MobKind::Stray
                    && chosen.item == "tipped_arrow"
                    && out.len() > before
                {
                    out[before].potion = Some("slowness");
                }
            }
        }
        // Hooks insérés à l'emplacement des pools conditionnels/sous-tables
        // JSON (ordre de tirage conservé).
        if kind == MobKind::Guardian && pool == 1 {
            roll_guardian_fish(looting, ctx, &mut out, rng);
        } else if kind == MobKind::ElderGuardian && pool == 2 {
            roll_guardian_fish(looting, ctx, &mut out, rng);
        } else if kind == MobKind::Creeper && pool == 0 {
            roll_creeper_music_disc(ctx, &mut out, rng);
        } else if kind == MobKind::Turtle && pool == 0 {
            roll_turtle_bowl(ctx, &mut out);
        }
    }
    // `Creeper.dropCustomDeathLoot` : un creeper tué par un autre creeper
    // (`entity != this && entity instanceof Creeper`) lâche une tête si le
    // tueur `canDropMobsSkull()` (`isPowered() && droppedSkulls < 1`), puis
    // `increaseDroppedSkulls()`.
    if kind == MobKind::Creeper && matches!(ctx.killer, Some(DeathKiller::ChargedCreeper)) {
        let can_drop = if let Some(shared) = ctx.shared_creeper_skulls {
            shared.try_claim_skull()
        } else {
            match ctx.charged_creeper_skulls {
                Some(cell) => {
                    let mut skulls = cell.get();
                    if skulls.can_drop_mobs_skull() {
                        skulls.increase_dropped_skulls();
                        cell.set(skulls);
                        true
                    } else {
                        false
                    }
                }
                None => true,
            }
        };
        if can_drop {
            push_fixed(&mut out, "creeper_head", 1, ctx);
        }
    }
    out
}

/// Pools de `entities/*.json` portant la condition `minecraft:killed_by_player`
/// (hors sous-tables dynamiques, filtrées dans leurs hooks).
fn pool_requires_player_kill(kind: MobKind, pool: u8) -> bool {
    matches!(
        (kind, pool),
        (MobKind::Blaze, 0)
            | (MobKind::CaveSpider, 1)
            | (MobKind::Drowned, 1)
            | (MobKind::ElderGuardian, 2)
            | (MobKind::Evoker, 1)
            | (MobKind::Husk, 1)
            | (MobKind::Phantom, 0)
            | (MobKind::Rabbit, 2)
            | (MobKind::Spider, 1)
            | (MobKind::Stray, 2)
            | (MobKind::Vindicator, 0)
            | (MobKind::WitherSkeleton, 2)
            | (MobKind::Zombie, 1)
            | (MobKind::ZombieVillager, 1)
            | (MobKind::ZombifiedPiglin, 2)
    )
}

/// Slime (`entities/slime.json`) : pool conditionné `type_specific.slime.size == 1`.
/// Tué par une grenouille → 1 slimeball (sans looting) ; sinon 0-2 + looting.
/// Les tailles > 1 ne droppent rien (la division est faite par l'app).
fn roll_slime_drops(
    looting: i32,
    ctx: &MobDeathContext<'_>,
    rng: &mut u32,
) -> Vec<DropStack> {
    let mut out = Vec::new();
    if ctx.slime_size != 1 {
        return out;
    }
    if ctx.killer.is_some_and(DeathKiller::is_frog) {
        push_fixed(&mut out, "slime_ball", 1, ctx);
    } else {
        push_item(
            &mut out,
            "slime_ball",
            0,
            2,
            true,
            0,
            looting,
            ctx.on_fire,
            rng,
        );
    }
    out
}

/// Magma cube (`entities/magma_cube.json`) : `magma_cream` seulement si
/// `size >= 2` et source non grenouille (`set_count uniform(-2..1)` → 1/4,
/// puis `looting_enchant`) ; grenouille → froglight selon sa variante.
fn roll_magma_cube_drops(
    looting: i32,
    ctx: &MobDeathContext<'_>,
    rng: &mut u32,
) -> Vec<DropStack> {
    let mut out = Vec::new();
    if let Some(variant) = ctx.killer.and_then(DeathKiller::frog_variant) {
        push_fixed(&mut out, variant.froglight(), 1, ctx);
        return out;
    }
    if ctx.killer.is_some_and(DeathKiller::is_frog) {
        // Entrée magma_cream inversée par la source grenouille, et froglight
        // sans variante ne passe pas `type_specific` : rien.
        return out;
    }
    if ctx.slime_size >= 2 {
        // `set_count` uniform(-2..1) borné à [0, maxStack] : seul 1 survit (1/4).
        let base = if rand_int(rng, 4) == 3 { 1u32 } else { 0 };
        let mut count = base;
        if looting > 0 {
            count += crate::entity::enchant_effects::looting_roll(rng, looting).max(0) as u32;
        }
        if count > 0 {
            push_fixed(&mut out, "magma_cream", count, ctx);
        }
    }
    out
}

/// Sous-table `gameplay/fishing/fish` des gardiens (pool 2 Guardian / pool 3
/// ElderGuardian) : `killed_by_player` + `random_chance_with_looting`
/// 0,025 + 0,01 × Looting, un poisson au poids (60/25/2/13).
fn roll_guardian_fish(
    looting: i32,
    ctx: &MobDeathContext<'_>,
    out: &mut Vec<DropStack>,
    rng: &mut u32,
) {
    if !ctx.killed_by_player {
        return;
    }
    let chance = crate::entity::enchant_effects::looting_chance_multiplier(
        GUARDIAN_FISH_CHANCE,
        looting,
        GUARDIAN_FISH_LOOTING_MULTIPLIER,
    );
    if rand01(rng) >= chance {
        return;
    }
    let total: u32 = FISHING_FISH_TABLE.iter().map(|(_, w)| *w).sum();
    let mut roll = rand_int(rng, total);
    let mut item = FISHING_FISH_TABLE[FISHING_FISH_TABLE.len() - 1].0;
    for &(name, weight) in &FISHING_FISH_TABLE {
        if roll < weight {
            item = name;
            break;
        }
        roll -= weight;
    }
    push_fixed(out, item, 1, ctx);
}

/// Pool 1 de `entities/creeper.json` : condition `entity_properties` sur le
/// tueur `type: #minecraft:skeletons` → un disque aléatoire du tag
/// `creeper_drop_music_discs` (12 entrées équiprobables).
fn roll_creeper_music_disc(
    ctx: &MobDeathContext<'_>,
    out: &mut Vec<DropStack>,
    rng: &mut u32,
) {
    if !ctx.killer.is_some_and(DeathKiller::is_skeleton_tag) {
        return;
    }
    let idx = rand_int(rng, CREEPER_DROP_MUSIC_DISCS.len() as u32) as usize;
    push_fixed(out, CREEPER_DROP_MUSIC_DISCS[idx], 1, ctx);
}

/// Pool 1 de `entities/turtle.json` : condition `damage_source_properties`
/// (`tags: minecraft:is_lightning`) → un bol.
fn roll_turtle_bowl(ctx: &MobDeathContext<'_>, out: &mut Vec<DropStack>) {
    if ctx.damage.is_lightning {
        push_fixed(out, "bowl", 1, ctx);
    }
}

/// Id d'item (`items.json`) en `u16` — `None` si les données manquent.
/// (`minecraft_data::item_id_u16` n'est pas ré-exporté par le module.)
pub fn item_id(name: &str) -> Option<u16> {
    minecraft_data::item_id_by_name(name).and_then(|i| u16::try_from(i).ok())
}

/// Recette de cuisson `furnace_smelt` des butins d'entités 1.20.1 : les
/// entrées qui portent la fonction (condition `flags.is_on_fire`) sont
/// remplacées par leur résultat de cuisson (`SmeltItemFunction` conserve la
/// quantité). `None` = aucune recette de fonte pour cet item.
pub fn smelt_item(item: &str) -> Option<&'static str> {
    Some(match item {
        "beef" => "cooked_beef",
        "porkchop" => "cooked_porkchop",
        "chicken" => "cooked_chicken",
        "mutton" => "cooked_mutton",
        "rabbit" => "cooked_rabbit",
        "cod" => "cooked_cod",
        "salmon" => "cooked_salmon",
        "potato" => "baked_potato",
        _ => return None,
    })
}

/// Ajoute un drop résolu (quantité uniforme min..=max + `looting_enchant`,
/// 0 = rien). `LootingEnchantFunction` s'applique après `set_count`, puis
/// borne le total au `limit` de l'entrée s'il est défini. `on_fire` applique
/// `furnace_smelt` à l'item final.
#[allow(clippy::too_many_arguments)]
fn push_item(
    out: &mut Vec<DropStack>,
    item: &str,
    min: u32,
    max: u32,
    looting_count: bool,
    looting_count_limit: u32,
    looting: i32,
    on_fire: bool,
    rng: &mut u32,
) {
    let span = max.saturating_sub(min);
    let extra = if span > 0 {
        ((rand01(rng) * (span + 1) as f32) as u32).min(span)
    } else {
        0
    };
    let mut count = min + extra;
    if looting_count {
        let bonus = crate::entity::enchant_effects::looting_roll(rng, looting) as u32;
        count = count.saturating_add(bonus);
        if looting_count_limit > 0 {
            count = count.min(looting_count_limit);
        }
    }
    if count == 0 {
        return;
    }
    let item = if on_fire {
        smelt_item(item).unwrap_or(item)
    } else {
        item
    };
    let block_id = render_block(item);
    let iid = item_id(item).unwrap_or(block_id);
    if iid == 0 && block_id == 0 {
        return;
    }
    out.push(DropStack {
        item_id: iid,
        block_id,
        count,
        potion: None,
    });
}

/// Ajoute un drop à quantité fixe (sans tirage), avec `furnace_smelt` si la
/// victime brûle.
fn push_fixed(out: &mut Vec<DropStack>, item: &str, count: u32, ctx: &MobDeathContext<'_>) {
    if count == 0 {
        return;
    }
    let item = if ctx.on_fire {
        smelt_item(item).unwrap_or(item)
    } else {
        item
    };
    let block_id = render_block(item);
    let iid = item_id(item).unwrap_or(block_id);
    if iid == 0 && block_id == 0 {
        return;
    }
    out.push(DropStack {
        item_id: iid,
        block_id,
        count,
        potion: None,
    });
}

/// Bloc de rendu/ramassage d'un item de mob : bloc homonyme ou équivalent
/// visuel documenté (cf. doc de module), sinon la règle du moteur.
pub fn render_block(item: &str) -> u16 {
    if let Some(id) = minecraft_data::id_by_name(item) {
        return id; // bloc homonyme (white_wool, carrots…)
    }
    let fallback = match item {
        "leather" => "brown_wool",
        "beef" | "cooked_beef" => "red_wool",
        "porkchop" | "cooked_porkchop" => "pink_wool",
        "mutton" | "cooked_mutton" => "pink_wool",
        "chicken" | "cooked_chicken" => "white_wool",
        "rabbit" | "cooked_rabbit" => "white_wool",
        "cod" | "cooked_cod" | "salmon" | "cooked_salmon" | "tropical_fish" => "pink_wool",
        "pufferfish" => "yellow_wool",
        "potato" | "baked_potato" => "potatoes",
        "rabbit_hide" => "brown_wool",
        "rabbit_foot" => "brown_wool",
        "feather" => "white_wool",
        "rotten_flesh" => "brown_wool",
        "bone" => "bone_block",
        "bone_meal" => "bone_block",
        "gunpowder" => "gravel",
        "iron_ingot" => "iron_block",
        "copper_ingot" => "copper_block",
        "gold_ingot" => "gold_block",
        "gold_nugget" => "gold_block",
        "emerald" => "emerald_block",
        "coal" => "coal_block",
        "spider_eye" => "red_mushroom_block",
        "ender_pearl" => "cyan_wool",
        "arrow" | "tipped_arrow" => "oak_planks",
        "string" => "white_wool",
        "ink_sac" => "black_wool",
        "glow_ink_sac" => "cyan_wool",
        "prismarine_shard" => "prismarine",
        "prismarine_crystals" => "prismarine",
        "blaze_rod" => "blaze_rod",
        "magma_cream" => "magma_block",
        "ghast_tear" => "white_wool",
        "phantom_membrane" => "brown_wool",
        "shulker_shell" => "purpur_block",
        "slime_ball" => "slime_block",
        "snowball" => "snow_block",
        "seagrass" => "seagrass",
        "bamboo" => "bamboo",
        "poppy" => "poppy",
        "sculk_catalyst" => "sculk_catalyst",
        "totem_of_undying" => "gold_block",
        "saddle" => "brown_wool",
        "wither_skeleton_skull" => "wither_skeleton_skull",
        "bowl" => "oak_planks",
        // Disques de musique : rendu au sol sur un jukebox (pas de bloc homonyme).
        "music_disc_13" | "music_disc_cat" | "music_disc_blocks" | "music_disc_chirp"
        | "music_disc_far" | "music_disc_mall" | "music_disc_mellohi" | "music_disc_stal"
        | "music_disc_strad" | "music_disc_ward" | "music_disc_11" | "music_disc_wait" => {
            "jukebox"
        }
        _ => "",
    };
    if !fallback.is_empty() {
        if let Some(id) = minecraft_data::id_by_name(fallback) {
            return id;
        }
    }
    // Dernier recours : la règle du moteur (bloc homonyme/équivalent visuel,
    // sinon l'id d'item tel quel — rendu approximatif documenté).
    crate::app::item_render_block(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(minecraft_data::init(), "minecraft_data_json absent");
    }

    /// Chaque mob a une table (éventuellement vide si le loot table Vanilla
    /// n'a aucun butin au sol) et chaque entrée est résoluble au rendu.
    #[test]
    fn tables_completes_et_rendu_resolu() {
        data();
        for kind in MobKind::ALL {
            for d in drop_table(kind) {
                assert!(
                    d.min <= d.max && d.max <= 15,
                    "{:?} : bornes {}..{}",
                    kind,
                    d.min,
                    d.max
                );
                assert!(
                    (0.0..=1.0).contains(&d.chance),
                    "{:?} : chance {}",
                    kind,
                    d.chance
                );
                assert!(d.weight >= 1);
                assert!(
                    d.looting_chance_multiplier >= 0.0,
                    "{:?} : multiplicateur {}",
                    kind,
                    d.looting_chance_multiplier
                );
                if d.looting_chance_multiplier > 0.0 {
                    assert!(!d.looting_count, "pool rare + butin commun : {}", d.item);
                }
                if d.looting_count_limit > 0 {
                    assert!(d.looting_count, "plafond sans looting_enchant : {}", d.item);
                }
                assert_ne!(render_block(d.item), 0, "{} sans rendu", d.item);
            }
        }
    }

    /// Quantités dans les bornes des tables (vérification déterministe).
    #[test]
    fn quantites_dans_les_bornes() {
        let mut rng = 0x0BAD_C0DEu32;
        for _ in 0..2_000 {
            for kind in MobKind::ALL {
                for d in roll_mob_drops(kind, &mut rng) {
                    // Max Vanilla des tables : 15 (boule de neige du golem).
                    assert!(
                        d.count >= 1 && d.count <= 15,
                        "{:?} : {} × {}",
                        kind,
                        d.count,
                        d.item_id
                    );
                    assert!(d.item_id != 0 && d.block_id != 0, "{:?} : drop vide", kind);
                }
            }
        }
    }

    /// Mouton : laine blanche 1 (toujours) + mouton cru 1-2.
    #[test]
    fn mouton_laine_et_mutton() {
        data();
        let wool = minecraft_data::id_by_name("white_wool").unwrap();
        let mut rng = 7u32;
        let mut seen_mutton = false;
        for _ in 0..100 {
            let drops = roll_mob_drops(MobKind::Sheep, &mut rng);
            assert_eq!(drops[0].block_id, wool);
            assert_eq!(drops[0].count, 1);
            assert_eq!(drops[0].item_id, item_id("white_wool").unwrap());
            for d in &drops[1..] {
                assert_eq!(d.item_id, item_id("mutton").unwrap());
                assert!((1..=2).contains(&d.count));
                seen_mutton = true;
            }
        }
        assert!(seen_mutton, "le mouton doit dropper du mutton");
    }

    /// Vache : cuir 0-2 + bœuf cru 1-3 ; cochon : côtelette 1-3.
    #[test]
    fn vache_et_cochon() {
        data();
        let leather = item_id("leather").unwrap();
        let beef = item_id("beef").unwrap();
        let porkchop = item_id("porkchop").unwrap();
        let mut rng = 99u32;
        let (mut cuir, mut boeuf) = (0u32, 0u32);
        for _ in 0..200 {
            for d in roll_mob_drops(MobKind::Cow, &mut rng) {
                if d.item_id == leather {
                    assert!((1..=2).contains(&d.count));
                    cuir += 1;
                } else if d.item_id == beef {
                    assert!((1..=3).contains(&d.count));
                    boeuf += 1;
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
            }
            for d in roll_mob_drops(MobKind::Pig, &mut rng) {
                assert_eq!(d.item_id, porkchop);
                assert!((1..=3).contains(&d.count));
            }
        }
        assert!(cuir > 0 && boeuf > 0, "cuir {cuir}, bœuf {boeuf}");
    }

    /// Squelette : os 0-2 + flèches 0-2 ; creeper : poudre 0-2.
    #[test]
    fn squelette_et_creeper() {
        data();
        let bone = item_id("bone").unwrap();
        let arrow = item_id("arrow").unwrap();
        let gunpowder = item_id("gunpowder").unwrap();
        let mut rng = 0xABCDu32;
        let (mut os, mut fleches) = (0u32, 0u32);
        for _ in 0..200 {
            for d in roll_mob_drops(MobKind::Skeleton, &mut rng) {
                if d.item_id == bone {
                    os += 1;
                } else if d.item_id == arrow {
                    fleches += 1;
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
                assert!((1..=2).contains(&d.count));
            }
            for d in roll_mob_drops(MobKind::Creeper, &mut rng) {
                assert_eq!(d.item_id, gunpowder);
                assert!((1..=2).contains(&d.count));
            }
        }
        assert!(os > 0 && fleches > 0, "os {os}, flèches {fleches}");
    }

    /// Zombie : chair putride 0-2 toujours, tirage rare ≈ 2,5 % (un seul item
    /// parmi fer/carotte/pomme de terre — pool unique `rolls=1`).
    #[test]
    fn zombie_chair_et_tirage_rare() {
        data();
        let flesh = item_id("rotten_flesh").unwrap();
        let rare: Vec<u16> = ZOMBIE_RARE_ITEMS
            .iter()
            .map(|n| item_id(n).unwrap())
            .collect();
        let mut rng = 0x1234_5678u32;
        const N: u32 = 20_000;
        let mut rares = 0u32;
        for _ in 0..N {
            let drops = roll_mob_drops(MobKind::Zombie, &mut rng);
            for d in &drops {
                assert!(
                    d.item_id == flesh || rare.contains(&d.item_id),
                    "drop inattendu : {}",
                    d.item_id
                );
            }
            // Jamais deux objets rares dans le même butin (pool unique).
            let rare_count = drops.iter().filter(|d| rare.contains(&d.item_id)).count();
            assert!(rare_count <= 1);
            rares += rare_count as u32;
        }
        let ratio = rares as f32 / N as f32;
        assert!(
            (ratio - ZOMBIE_RARE_CHANCE).abs() < 0.01,
            "rare = {:.4}",
            ratio
        );
        // Les trois items apparaissent (tirage uniforme).
        let mut seen = [false; 3];
        let mut rng = 0xFEEDu32;
        for _ in 0..20_000 {
            for d in roll_mob_drops(MobKind::Zombie, &mut rng) {
                for (i, id) in rare.iter().enumerate() {
                    if d.item_id == *id {
                        seen[i] = true;
                    }
                }
            }
        }
        assert!(
            seen.iter().all(|s| *s),
            "les 3 objets rares doivent apparaître"
        );
    }

    /// Araignée : fil 0-2 + œil 1/3 ; enderman : perle 0-1.
    #[test]
    fn araignee_et_enderman() {
        data();
        let string = item_id("string").unwrap();
        let eye = item_id("spider_eye").unwrap();
        let pearl = item_id("ender_pearl").unwrap();
        let mut rng = 0xBEEFu32;
        let (mut fils, mut yeux, mut perles) = (0u32, 0u32, 0u32);
        const N: u32 = 4_000;
        for _ in 0..N {
            for d in roll_mob_drops(MobKind::Spider, &mut rng) {
                if d.item_id == string {
                    fils += 1;
                } else if d.item_id == eye {
                    yeux += 1;
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
            }
            for d in roll_mob_drops(MobKind::Enderman, &mut rng) {
                assert_eq!(d.item_id, pearl);
                assert!(d.count <= 1);
                perles += 1;
            }
        }
        let ratio_yeux = yeux as f32 / N as f32;
        assert!(
            (ratio_yeux - SPIDER_EYE_CHANCE).abs() < 0.05,
            "œil = {:.3}",
            ratio_yeux
        );
        assert!(fils > 0 && perles > 0);
    }

    /// Poulet : plume 0-2 + poulet cru 1 ; lapin : peau/lapin/patte.
    #[test]
    fn poulet_et_lapin() {
        data();
        let feather = item_id("feather").unwrap();
        let chicken = item_id("chicken").unwrap();
        let hide = item_id("rabbit_hide").unwrap();
        let rabbit = item_id("rabbit").unwrap();
        let foot = item_id("rabbit_foot").unwrap();
        let mut rng = 0xDEAD_BEEFu32;
        let mut pattes = 0u32;
        const N: u32 = 4_000;
        for _ in 0..N {
            let drops = roll_mob_drops(MobKind::Chicken, &mut rng);
            let poulet = drops.iter().find(|d| d.item_id == chicken);
            assert!(
                poulet.is_some() && poulet.unwrap().count == 1,
                "poulet cru 1"
            );
            for d in &drops {
                assert!(d.item_id == feather || d.item_id == chicken);
                assert!((1..=2).contains(&d.count));
            }
            for d in roll_mob_drops(MobKind::Rabbit, &mut rng) {
                assert!(
                    d.item_id == hide || d.item_id == rabbit || d.item_id == foot,
                    "drop inattendu : {}",
                    d.item_id
                );
                if d.item_id == foot {
                    pattes += 1;
                }
            }
        }
        let ratio = pattes as f32 / N as f32;
        assert!((ratio - 0.1).abs() < 0.03, "patte = {:.3}", ratio);
    }

    /// Nouveaux mobs : golem de fer (pavot 0-2 + fer 3-5), golem de neige
    /// (boule de neige 0-15), poule aquatique… valeurs Vanilla ponctuelles.
    #[test]
    fn butins_vanilla_ponctuels() {
        data();
        let mut rng = 0x5EEDu32;
        let (mut poppy, mut iron) = (false, false);
        for _ in 0..200 {
            for d in roll_mob_drops(MobKind::IronGolem, &mut rng) {
                if d.item_id == item_id("poppy").unwrap() {
                    assert!((1..=2).contains(&d.count));
                    poppy = true;
                } else if d.item_id == item_id("iron_ingot").unwrap() {
                    assert!((3..=5).contains(&d.count));
                    iron = true;
                }
            }
            for d in roll_mob_drops(MobKind::SnowGolem, &mut rng) {
                assert_eq!(d.item_id, item_id("snowball").unwrap());
                assert!(d.count <= 15);
            }
        }
        assert!(poppy && iron);
        // Sirène : écaille de shulker 50 %.
        let mut shells = 0;
        for _ in 0..400 {
            shells += roll_mob_drops(MobKind::Shulker, &mut rng).len();
        }
        assert!(
            (0.35..0.65).contains(&(shells as f32 / 400.0)),
            "écaille = {}",
            shells
        );
    }

    /// Looting : `looting_enchant` (`uniform(0,1)`, plafond) sur les entrées
    /// qui le portent, sans tirage supplémentaire au niveau 0 ; les tables
    /// 1.20.1 sans `looting_enchant` (chat, poissons crus) restent bornées.
    #[test]
    fn looting_quantites_et_plafond() {
        data();
        // Sans Looting : même résultat et même consommation du PRNG.
        let mut rng_a = 0x1357_9BDFu32;
        let mut rng_b = rng_a;
        assert_eq!(
            roll_mob_drops(MobKind::Cow, &mut rng_a),
            roll_mob_drops_with_looting(MobKind::Cow, 0, &mut rng_b)
        );
        assert_eq!(rng_a, rng_b, "niveau 0 ne doit pas tirer de bonus");

        // Métadonnées rares / plafond issues des JSON Vanilla.
        let shulker = &drop_table(MobKind::Shulker)[0];
        assert_eq!(shulker.looting_chance_multiplier, 0.0625);
        let copper = &drop_table(MobKind::Drowned)[1];
        assert_eq!(copper.looting_chance_multiplier, 0.02);
        let foot = &drop_table(MobKind::Rabbit)[2];
        assert_eq!(foot.looting_chance_multiplier, 0.03);
        let tipped = &drop_table(MobKind::Stray)[2];
        assert!(tipped.looting_count);
        assert_eq!(tipped.looting_count_limit, 1);
        let cat = &drop_table(MobKind::Cat)[0];
        assert!(!cat.looting_count, "le chat n'a pas looting_enchant en 1.20.1");

        // Vache avec Looting III : cuir 0-2 + bonus 0..3 (max 5), bœuf 1-3 +
        // bonus 0..3 (max 6). Le bonus doit effectivement dépasser les bornes
        // de base.
        let leather = item_id("leather").unwrap();
        let beef = item_id("beef").unwrap();
        let mut rng = 0x2468_ACE0u32;
        let (mut max_leather, mut max_beef) = (0u32, 0u32);
        for _ in 0..2_000 {
            for d in roll_mob_drops_with_looting(MobKind::Cow, 3, &mut rng) {
                if d.item_id == leather {
                    assert!(d.count <= 5, "cuir {}", d.count);
                    max_leather = max_leather.max(d.count);
                } else if d.item_id == beef {
                    assert!(d.count <= 6, "bœuf {}", d.count);
                    max_beef = max_beef.max(d.count);
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
            }
        }
        assert!(max_leather >= 3, "cuir max = {max_leather}");
        assert!(max_beef >= 4, "bœuf max = {max_beef}");

        // Stray : la flèche empoisonnée est plafonnée à 1 même avec Looting III,
        // tandis que flèches et os montent jusqu'à 5.
        let arrow = item_id("arrow").unwrap();
        let bone = item_id("bone").unwrap();
        let tipped_arrow = item_id("tipped_arrow").unwrap();
        let mut rng = 0x0F1E_2D3Cu32;
        let (mut max_arrow, mut max_bone) = (0u32, 0u32);
        for _ in 0..2_000 {
            for d in roll_mob_drops_with_looting(MobKind::Stray, 3, &mut rng) {
                if d.item_id == tipped_arrow {
                    assert_eq!(d.count, 1, "tipped_arrow plafonnée à 1");
                } else if d.item_id == arrow {
                    assert!(d.count <= 5);
                    max_arrow = max_arrow.max(d.count);
                } else if d.item_id == bone {
                    assert!(d.count <= 5);
                    max_bone = max_bone.max(d.count);
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
            }
        }
        assert!(max_arrow >= 3 && max_bone >= 3, "{max_arrow} / {max_bone}");

        // Chat : pas de looting_enchant → toujours 0-2.
        let string = item_id("string").unwrap();
        let mut rng = 0x5A5A_1234u32;
        for _ in 0..6_000 {
            for d in roll_mob_drops_with_looting(MobKind::Cat, 3, &mut rng) {
                assert_eq!(d.item_id, string);
                assert!(d.count <= 2, "chat sans looting : {}", d.count);
            }
        }
    }

    /// `random_chance_with_looting` : la chance rare augmente du multiplicateur
    /// de la table (zombie 2,5 % + 1 %/niveau ; shulker 50 % + 6,25 %/niveau).
    #[test]
    fn looting_chances_rares() {
        data();
        let rare: Vec<u16> = ZOMBIE_RARE_ITEMS
            .iter()
            .map(|n| item_id(n).unwrap())
            .collect();
        let mut rng = 0xDEAD_BEEFu32;
        const N: u32 = 40_000;
        let mut rares = 0u32;
        for _ in 0..N {
            for d in roll_mob_drops_with_looting(MobKind::Zombie, 3, &mut rng) {
                if rare.contains(&d.item_id) {
                    rares += 1;
                }
            }
        }
        let rate = rares as f32 / N as f32;
        assert!(
            (rate - 0.055).abs() < 0.008,
            "zombie Looting III = {rate:.4} (attendu 0,055)"
        );

        let mut rng = 0x1122_3344u32;
        const M: u32 = 8_000;
        let mut shells = 0u32;
        for _ in 0..M {
            shells += roll_mob_drops_with_looting(MobKind::Shulker, 3, &mut rng).len() as u32;
        }
        let rate = shells as f32 / M as f32;
        assert!(
            (rate - 0.6875).abs() < 0.04,
            "shulker Looting III = {rate:.4} (attendu 0,6875)"
        );
    }

    fn item_named(drops: &[DropStack], name: &str) -> u32 {
        let id = item_id(name).unwrap();
        drops
            .iter()
            .filter(|d| d.item_id == id)
            .map(|d| d.count)
            .sum()
    }

    /// Slime (`entities/slime.json`) : taille 1 seulement, 0-2 + looting (sauf
    /// grenouille → exactement 1) ; tailles 2/4 : aucun drop.
    #[test]
    fn slime_drops_taille_et_grenouille() {
        data();
        let slime = item_id("slime_ball").unwrap();
        let mut rng = 0x51A1_0001u32;
        let mut seen = [false; 3];
        for _ in 0..200 {
            let drops = roll_mob_drops_with_context(
                MobKind::Slime,
                0,
                &MobDeathContext::player().with_slime_size(1),
                &mut rng,
            );
            assert!(drops.len() <= 1);
            for d in &drops {
                assert_eq!(d.item_id, slime);
                assert!((1..=2).contains(&d.count));
                seen[d.count as usize] = true;
            }
        }
        assert!(seen[1] && seen[2], "0-2 : 1 et 2 doivent apparaître");
        for size in [2, 4] {
            for _ in 0..20 {
                assert!(roll_mob_drops_with_context(
                    MobKind::Slime,
                    0,
                    &MobDeathContext::player().with_slime_size(size),
                    &mut rng,
                )
                .is_empty());
            }
        }
        // Looting : la slimeball dépasse 2 (max 2 + 3 = 5).
        let mut max = 0u32;
        for _ in 0..500 {
            for d in roll_mob_drops_with_context(
                MobKind::Slime,
                3,
                &MobDeathContext::player().with_slime_size(1),
                &mut rng,
            ) {
                max = max.max(d.count);
            }
        }
        assert!(max >= 3, "slime Looting III max = {max}");
        // Grenouille : 1 slimeball fixe, sans looting, taille 1 uniquement.
        for _ in 0..20 {
            let drops = roll_mob_drops_with_context(
                MobKind::Slime,
                3,
                &MobDeathContext::frog_killer(FrogVariant::Temperate).with_slime_size(1),
                &mut rng,
            );
            assert_eq!(drops.len(), 1);
            assert_eq!(drops[0].item_id, slime);
            assert_eq!(drops[0].count, 1);
        }
        for size in [2, 4] {
            assert!(roll_mob_drops_with_context(
                MobKind::Slime,
                0,
                &MobDeathContext::frog_killer(FrogVariant::Warm).with_slime_size(size),
                &mut rng,
            )
            .is_empty());
        }
    }

    /// Magma cube (`entities/magma_cube.json`) : magma cream 1/4 si taille ≥ 2
    /// et source non grenouille (+ looting), froglight par variante de grenouille.
    #[test]
    fn magma_cube_magma_cream_et_froglights() {
        data();
        let cream = item_id("magma_cream").unwrap();
        let mut rng = 0x4D46_0001u32;
        const N: u32 = 4_000;
        let mut hits = 0u32;
        for _ in 0..N {
            let drops = roll_mob_drops_with_context(
                MobKind::MagmaCube,
                0,
                &MobDeathContext::player().with_slime_size(4),
                &mut rng,
            );
            assert!(drops.len() <= 1);
            for d in &drops {
                assert_eq!(d.item_id, cream);
                assert_eq!(d.count, 1, "set_count uniform(-2..1) → 1 au plus");
                hits += 1;
            }
        }
        let rate = hits as f32 / N as f32;
        assert!(
            (rate - 0.25).abs() < 0.025,
            "magma cream = {rate:.4} (attendu 0,25)"
        );
        for _ in 0..50 {
            assert!(roll_mob_drops_with_context(
                MobKind::MagmaCube,
                0,
                &MobDeathContext::player().with_slime_size(1),
                &mut rng,
            )
            .is_empty());
        }
        // Grenouille (toute taille) → froglight correspondant, jamais magma cream.
        for size in [1, 2, 4] {
            for variant in [FrogVariant::Warm, FrogVariant::Cold, FrogVariant::Temperate] {
                let id = item_id(variant.froglight()).unwrap();
                for _ in 0..10 {
                    let drops = roll_mob_drops_with_context(
                        MobKind::MagmaCube,
                        3,
                        &MobDeathContext::frog_killer(variant).with_slime_size(size),
                        &mut rng,
                    );
                    assert_eq!(drops.len(), 1);
                    assert_eq!(drops[0].item_id, id);
                    assert_eq!(drops[0].count, 1);
                }
            }
        }
        // Looting III : le bonus s'ajoute même quand le set_count de base vaut 0.
        let mut max = 0u32;
        let mut looting_hits = 0u32;
        for _ in 0..4_000 {
            for d in roll_mob_drops_with_context(
                MobKind::MagmaCube,
                3,
                &MobDeathContext::player().with_slime_size(2),
                &mut rng,
            ) {
                assert_eq!(d.item_id, cream);
                looting_hits += 1;
                max = max.max(d.count);
            }
        }
        assert!(looting_hits as f32 / 4_000.0 > 0.25);
        assert!(max >= 2, "Looting III doit dépasser 1 : max = {max}");
    }

    /// Stray : `set_potion` (`minecraft:slowness`) du pool 2
    /// (`killed_by_player`) porté par `DropStack.potion` ; flèche et os sans
    /// potion ; pool 2 absent si le tueur n'est pas le joueur.
    #[test]
    fn stray_fleche_empoisonnee_slowness() {
        data();
        let tipped = item_id("tipped_arrow").unwrap();
        let arrow = item_id("arrow").unwrap();
        let bone = item_id("bone").unwrap();
        let mut rng = 0x57A7_0001u32;
        let mut seen_tipped = 0u32;
        for _ in 0..2_000 {
            for d in roll_mob_drops_with_context(
                MobKind::Stray,
                0,
                &MobDeathContext::player(),
                &mut rng,
            ) {
                if d.item_id == tipped {
                    assert_eq!(d.potion, Some("slowness"), "flèche trempée slowness");
                    assert_eq!(d.count, 1);
                    seen_tipped += 1;
                } else if d.item_id == arrow || d.item_id == bone {
                    assert_eq!(d.potion, None, "flèche/os sans potion");
                } else {
                    panic!("drop inattendu : {}", d.item_id);
                }
            }
        }
        assert!(seen_tipped > 50, "tipped_arrow du Stray ({seen_tipped})");
        // Sans `killed_by_player` : le pool 2 (`killed_by_player`) est ignoré.
        let mut rng = 0x57A7_0002u32;
        for _ in 0..500 {
            for d in roll_mob_drops_with_context(
                MobKind::Stray,
                0,
                &MobDeathContext::mob_killer(MobKind::Skeleton),
                &mut rng,
            ) {
                assert_ne!(d.item_id, tipped, "pas de tipped_arrow hors joueur");
                assert_eq!(d.potion, None);
            }
        }
    }

    /// `Creeper.droppedSkulls` : un creeper chargé (`DeathKiller::ChargedCreeper`)
    /// ne lâche qu'une seule tête (`canDropMobsSkull() = droppedSkulls < 1`),
    /// incrémenté par `increaseDroppedSkulls` ; un autre creeper a son propre
    /// compteur ; sans compteur branché, la tête reste accordée (compat).
    #[test]
    fn creeper_dropped_skulls_une_seule_tete() {
        data();
        let head = item_id("creeper_head").unwrap();
        let mut rng = 0x5C0115u32;
        let skulls = CreeperSkullDrops::new();
        assert_eq!(skulls.dropped_skulls(), 0);
        assert!(skulls.can_drop_mobs_skull());
        let cell = std::cell::Cell::new(skulls);
        let ctx = MobDeathContext::charged_creeper_killer_with_skulls(&cell);
        let first = roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx, &mut rng);
        assert_eq!(item_named(&first, "creeper_head"), 1);
        assert_eq!(cell.get().dropped_skulls(), 1);
        assert!(!cell.get().can_drop_mobs_skull());
        for _ in 0..10 {
            let later = roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx, &mut rng);
            assert_eq!(
                item_named(&later, "creeper_head"),
                0,
                "une seule tête par creeper chargé"
            );
            assert!(!later.iter().any(|d| d.item_id == head));
            assert_eq!(cell.get().dropped_skulls(), 1, "compteur inchangé");
        }
        // Un autre creeper chargé (autre compteur) peut lâcher sa tête.
        let other = std::cell::Cell::new(CreeperSkullDrops::new());
        let ctx_other = MobDeathContext::charged_creeper_killer().with_charged_creeper_skulls(&other);
        let drops = roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx_other, &mut rng);
        assert_eq!(item_named(&drops, "creeper_head"), 1);
        assert_eq!(other.get().dropped_skulls(), 1);
        // Creeper non chargé : pas de tête même avec un compteur vierge.
        let fresh = std::cell::Cell::new(CreeperSkullDrops::new());
        let ctx_plain = MobDeathContext::mob_killer(MobKind::Creeper)
            .with_charged_creeper_skulls(&fresh);
        let drops = roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx_plain, &mut rng);
        assert!(!drops.iter().any(|d| d.item_id == head));
        assert_eq!(fresh.get().dropped_skulls(), 0);
    }

    /// Creeper : disques via `#minecraft:skeletons` (skeleton, stray, wither
    /// skeleton ; chargé ou non), pas pour joueur/autre ; tête par creeper chargé.
    #[test]
    fn creeper_disques_et_tete() {
        data();
        let gunpowder = item_id("gunpowder").unwrap();
        let disc_ids: Vec<u16> = CREEPER_DROP_MUSIC_DISCS
            .iter()
            .map(|n| item_id(n).expect("item disque"))
            .collect();
        let mut rng = 0xC2EE_0001u32;
        // Joueur ou autre tueur : poudre uniquement.
        for ctx in [
            MobDeathContext::player(),
            MobDeathContext::mob_killer(MobKind::Zombie),
            MobDeathContext::mob_killer(MobKind::Creeper),
        ] {
            for _ in 0..100 {
                for d in roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx, &mut rng) {
                    assert_eq!(d.item_id, gunpowder);
                    assert!((1..=2).contains(&d.count));
                }
            }
        }
        // Tag #minecraft:skeletons : un disque exactement, quel que soit le
        // statut chargé (le JSON 1.20.1 ne porte pas de condition powered).
        for shooter in [MobKind::Skeleton, MobKind::Stray, MobKind::WitherSkeleton] {
            for _ in 0..100 {
                let drops = roll_mob_drops_with_context(
                    MobKind::Creeper,
                    0,
                    &MobDeathContext::mob_killer(shooter),
                    &mut rng,
                );
                let discs: Vec<&DropStack> = drops
                    .iter()
                    .filter(|d| disc_ids.contains(&d.item_id))
                    .collect();
                assert_eq!(discs.len(), 1, "{shooter:?} : un seul disque");
                assert_eq!(discs[0].count, 1);
                assert!(drops
                    .iter()
                    .all(|d| d.item_id == gunpowder || disc_ids.contains(&d.item_id)));
            }
        }
        // Les 12 disques du tag sont accessibles.
        let mut seen = [false; 12];
        for _ in 0..2_000 {
            for d in roll_mob_drops_with_context(
                MobKind::Creeper,
                0,
                &MobDeathContext::mob_killer(MobKind::Skeleton),
                &mut rng,
            ) {
                if let Some(i) = disc_ids.iter().position(|id| *id == d.item_id) {
                    seen[i] = true;
                }
            }
        }
        assert!(seen.iter().all(|s| *s), "les 12 disques doivent sortir");
        // Creeper chargé : le tueur d'un creeper lâche `creeper_head`.
        let head = item_id("creeper_head").unwrap();
        for _ in 0..30 {
            let drops = roll_mob_drops_with_context(
                MobKind::Creeper,
                0,
                &MobDeathContext::charged_creeper_killer(),
                &mut rng,
            );
            assert_eq!(item_named(&drops, "creeper_head"), 1);
        }
        // Creeper non chargé : pas de tête ; autre victime : pas de tête.
        let drops =
            roll_mob_drops_with_context(MobKind::Creeper, 0, &MobDeathContext::mob_killer(MobKind::Creeper), &mut rng);
        assert!(!drops.iter().any(|d| d.item_id == head));
        let drops = roll_mob_drops_with_context(
            MobKind::Zombie,
            0,
            &MobDeathContext::charged_creeper_killer(),
            &mut rng,
        );
        assert!(!drops.iter().any(|d| d.item_id == head));
    }

    /// Guardian/ElderGuardian : sous-table poisson 2,5 % + looting (killed_by_player),
    /// wet_sponge conditionné joueur (Elder), armure de marée 1/5, furnace_smelt.
    #[test]
    fn gardiens_poissons_sponge_et_cuisson() {
        data();
        let fish_ids: Vec<u16> = FISHING_FISH_TABLE
            .iter()
            .map(|(n, _)| item_id(n).expect("poisson"))
            .collect();
        let sponge = item_id("wet_sponge").unwrap();
        let shard = item_id("prismarine_shard").unwrap();
        let crystals = item_id("prismarine_crystals").unwrap();
        let trim = item_id("tide_armor_trim_smithing_template").unwrap();
        let mut rng = 0x600D_0001u32;
        const N: u32 = 20_000;
        let mut fish = 0u32;
        for _ in 0..N {
            for d in roll_mob_drops_with_context(
                MobKind::Guardian,
                0,
                &MobDeathContext::player(),
                &mut rng,
            ) {
                assert!(
                    d.item_id == shard || d.item_id == crystals || fish_ids.contains(&d.item_id),
                    "drop guardian inattendu : {}",
                    d.item_id
                );
                if fish_ids.contains(&d.item_id) {
                    fish += 1;
                }
            }
        }
        // Pool principal : cod 2/5 = 40 % ; sous-table rare : 2,5 % de poisson
        // (dont 60 % de cod), soit 40 % + 2,5 % = 42,5 % de poissons au total.
        let rate = fish as f32 / N as f32;
        assert!(
            (rate - 0.425).abs() < 0.008,
            "guardian poissons (pool 1 + sous-table rare) = {rate:.4} (attendu 0,425)"
        );

        const M: u32 = 12_000;
        let mut fish = 0u32;
        let mut trims = 0u32;
        for _ in 0..M {
            let drops = roll_mob_drops_with_context(
                MobKind::ElderGuardian,
                0,
                &MobDeathContext::player(),
                &mut rng,
            );
            assert_eq!(
                drops.iter().filter(|d| d.item_id == sponge).count(),
                1,
                "wet_sponge exactement une fois"
            );
            for d in &drops {
                if fish_ids.contains(&d.item_id) {
                    fish += 1;
                }
                if d.item_id == trim {
                    assert_eq!(d.count, 1);
                    trims += 1;
                }
            }
        }
        let fish_rate = fish as f32 / M as f32;
        // Pool principal : cod 3/6 = 50 % ; sous-table rare : +2,5 %.
        assert!(
            (fish_rate - 0.525).abs() < 0.01,
            "elder poissons (pool 1 + sous-table rare) = {fish_rate:.4} (attendu 0,525)"
        );
        let trim_rate = trims as f32 / M as f32;
        assert!(
            (trim_rate - 0.2).abs() < 0.03,
            "armure de marée = {trim_rate:.4} (attendu 0,2)"
        );

        // Hors kill joueur : ni wet_sponge, ni sous-table rare (salmon/
        // tropical_fish/pufferfish), ni Looting appliqué ; le cod du pool
        // principal et l'armure de marée restent possibles.
        let rare_fish_ids: Vec<u16> = FISHING_FISH_TABLE
            .iter()
            .filter(|(n, _)| *n != "cod")
            .map(|(n, _)| item_id(n).expect("poisson"))
            .collect();
        let cod = item_id("cod").unwrap();
        let mut saw_trim = false;
        for _ in 0..3_000 {
            let ctx = MobDeathContext::default().with_killed_by_player(false);
            for d in roll_mob_drops_with_context(MobKind::ElderGuardian, 3, &ctx, &mut rng) {
                assert!(
                    !rare_fish_ids.contains(&d.item_id),
                    "sous-table rare sans joueur"
                );
                assert_ne!(d.item_id, sponge, "sponge sans joueur");
                if d.item_id == trim {
                    saw_trim = true;
                }
                assert!(
                    d.item_id == shard || d.item_id == crystals || d.item_id == trim || d.item_id == cod
                );
            }
            for d in roll_mob_drops_with_context(MobKind::Guardian, 3, &ctx, &mut rng) {
                assert!(!rare_fish_ids.contains(&d.item_id));
                assert!(d.item_id == shard || d.item_id == crystals || d.item_id == cod);
            }
        }
        assert!(saw_trim, "l'armure de marée ne dépend pas de killed_by_player");

        // Looting III : elder poisson ≈ 50 % (cod) + 5,5 % (rare) = 55,5 %.
        const K: u32 = 20_000;
        let mut fish = 0u32;
        for _ in 0..K {
            for d in roll_mob_drops_with_context(
                MobKind::ElderGuardian,
                3,
                &MobDeathContext::player(),
                &mut rng,
            ) {
                if fish_ids.contains(&d.item_id) {
                    fish += 1;
                }
            }
        }
        let rate = fish as f32 / K as f32;
        assert!(
            (rate - 0.555).abs() < 0.012,
            "elder poissons Looting III = {rate:.4} (attendu 0,555)"
        );

        // Victime en feu : furnace_smelt transforme cod/salmon en cuits.
        let cod = item_id("cod").unwrap();
        let salmon = item_id("salmon").unwrap();
        let cooked_cod = item_id("cooked_cod").unwrap();
        let cooked_salmon = item_id("cooked_salmon").unwrap();
        let mut saw_cooked = false;
        for _ in 0..4_000 {
            let ctx = MobDeathContext::player().on_fire();
            for d in roll_mob_drops_with_context(MobKind::Guardian, 0, &ctx, &mut rng) {
                assert_ne!(d.item_id, cod, "cod cru malgré le feu");
                assert_ne!(d.item_id, salmon, "salmon cru malgré le feu");
                if d.item_id == cooked_cod || d.item_id == cooked_salmon {
                    saw_cooked = true;
                }
            }
        }
        assert!(saw_cooked, "le poisson doit sortir cuit");
    }

    /// Tortue : seagrass 0-2 + looting ; bol uniquement si tuée par un éclair
    /// (`damage_source_properties` tag `minecraft:is_lightning`).
    #[test]
    fn tortue_bol_eclair() {
        data();
        let seagrass = item_id("seagrass").unwrap();
        let bowl = item_id("bowl").unwrap();
        let mut rng = 0x7017_0001u32;
        for _ in 0..200 {
            let drops = roll_mob_drops_with_context(
                MobKind::Turtle,
                0,
                &MobDeathContext::player(),
                &mut rng,
            );
            for d in &drops {
                assert_eq!(d.item_id, seagrass);
                assert!((1..=2).contains(&d.count));
            }
        }
        let mut saw_seagrass = false;
        for _ in 0..200 {
            let ctx = MobDeathContext::player().with_lightning();
            let drops = roll_mob_drops_with_context(MobKind::Turtle, 3, &ctx, &mut rng);
            let bowls: Vec<&DropStack> = drops.iter().filter(|d| d.item_id == bowl).collect();
            assert_eq!(bowls.len(), 1, "un bol par éclair");
            assert_eq!(bowls[0].count, 1);
            for d in &drops {
                assert!(d.item_id == bowl || d.item_id == seagrass);
                if d.item_id == seagrass {
                    assert!((1..=5).contains(&d.count));
                    saw_seagrass = true;
                }
            }
        }
        assert!(saw_seagrass);
        // Sans éclair, jamais de bol.
        for _ in 0..200 {
            let drops = roll_mob_drops_with_context(
                MobKind::Turtle,
                3,
                &MobDeathContext::player(),
                &mut rng,
            );
            assert!(!drops.iter().any(|d| d.item_id == bowl));
        }
    }

    /// Mouton : laine de la couleur (1) si non tondu, aucune si tondu ;
    /// mutton 1-2 toujours, cuit si en feu (`entities/sheep/<couleur>.json`).
    #[test]
    fn mouton_couleur_tonte_et_cuisson() {
        data();
        let mutton = item_id("mutton").unwrap();
        let cooked = item_id("cooked_mutton").unwrap();
        let mut rng = 0x5EE9_0001u32;
        for color in SheepColor::ALL {
            let wool = item_id(color.wool_name()).unwrap();
            for _ in 0..20 {
                let drops = roll_mob_drops_with_context(
                    MobKind::Sheep,
                    0,
                    &MobDeathContext::player().with_sheep(color, false),
                    &mut rng,
                );
                assert_eq!(drops[0].item_id, wool, "laine {:?}", color);
                assert_eq!(drops[0].count, 1);
                for d in &drops[1..] {
                    assert_eq!(d.item_id, mutton);
                    assert!((1..=2).contains(&d.count));
                }
                let sheared = roll_mob_drops_with_context(
                    MobKind::Sheep,
                    0,
                    &MobDeathContext::player().with_sheep(color, true),
                    &mut rng,
                );
                assert!(!sheared.iter().any(|d| d.item_id == wool));
                assert_eq!(sheared.len(), 1, "mouton tondu : mutton seulement");
                assert_eq!(sheared[0].item_id, mutton);
                assert!((1..=2).contains(&sheared[0].count));
            }
        }
        for _ in 0..50 {
            let drops = roll_mob_drops_with_context(
                MobKind::Sheep,
                0,
                &MobDeathContext::player()
                    .with_sheep(SheepColor::Red, false)
                    .on_fire(),
                &mut rng,
            );
            assert!(drops.iter().all(|d| d.item_id == item_id("red_wool").unwrap()
                || d.item_id == cooked));
            assert!(drops.iter().any(|d| d.item_id == cooked));
        }
    }

    /// Conditions `killed_by_player` des pools et `furnace_smelt` : un mob tué
    /// hors joueur ne lâche pas les rares, et le Looting ne s'applique pas.
    #[test]
    fn conditions_killed_by_player_et_cuisson() {
        data();
        let blaze_rod = item_id("blaze_rod").unwrap();
        let eye = item_id("spider_eye").unwrap();
        let rare: Vec<u16> = ZOMBIE_RARE_ITEMS
            .iter()
            .map(|n| item_id(n).unwrap())
            .collect();
        let mut rng = 0x0C0F_FEE1u32;
        let non_player = MobDeathContext::default().with_killed_by_player(false);
        let mut player_blaze = 0u32;
        for _ in 0..400 {
            for d in roll_mob_drops_with_context(MobKind::Blaze, 3, &non_player, &mut rng) {
                assert_ne!(d.item_id, blaze_rod, "blaze rod sans joueur");
            }
            for d in roll_mob_drops_with_context(MobKind::Spider, 3, &non_player, &mut rng) {
                assert_ne!(d.item_id, eye, "œil d'araignée sans joueur");
                assert!(d.count <= 2, "sans joueur, pas de looting");
            }
            for d in roll_mob_drops_with_context(MobKind::Zombie, 3, &non_player, &mut rng) {
                assert!(!rare.contains(&d.item_id), "rare de zombie sans joueur");
                assert!(d.count <= 2, "sans joueur, pas de looting : {}", d.count);
            }
            for d in roll_mob_drops_with_context(MobKind::Blaze, 0, &MobDeathContext::player(), &mut rng) {
                if d.item_id == blaze_rod {
                    player_blaze += 1;
                }
            }
        }
        assert!(player_blaze > 0, "blaze tué par le joueur : blaze rod");

        // `furnace_smelt` : vache en feu → cooked_beef, jamais beef.
        let beef = item_id("beef").unwrap();
        let cooked_beef = item_id("cooked_beef").unwrap();
        let mut saw_cooked = false;
        for _ in 0..100 {
            let ctx = MobDeathContext::player().on_fire();
            for d in roll_mob_drops_with_context(MobKind::Cow, 0, &ctx, &mut rng) {
                assert_ne!(d.item_id, beef);
                if d.item_id == cooked_beef {
                    saw_cooked = true;
                }
            }
        }
        assert!(saw_cooked);
        // Zombie en feu : potato → baked_potato (jamais potato cuit en place).
        let ctx = MobDeathContext::player().with_killed_by_player(true).on_fire();
        for _ in 0..2_000 {
            for d in roll_mob_drops_with_context(MobKind::Zombie, 0, &ctx, &mut rng) {
                assert_ne!(d.item_id, item_id("potato").unwrap());
            }
        }
    }

    /// Compteur `droppedSkulls` partagé (`Arc<SharedCreeperSkulls>`) : plusieurs
    /// creepers tués par la même explosion de creeper chargé ne lâchent qu'une
    /// seule tête (`Creeper.dropCustomDeathLoot`).
    #[test]
    fn creeper_charge_partage_une_seule_tete() {
        data();
        let head = item_id("creeper_head").unwrap();
        let shared = std::sync::Arc::new(SharedCreeperSkulls::new());
        let mut rng = 0xC2E3_0001u32;
        let ctx = MobDeathContext::charged_creeper_killer()
            .with_shared_creeper_skulls(shared.as_ref());
        let mut heads = 0u32;
        for _ in 0..8 {
            for d in roll_mob_drops_with_context(MobKind::Creeper, 0, &ctx, &mut rng) {
                if d.item_id == head {
                    heads += 1;
                }
            }
        }
        assert_eq!(heads, 1, "une seule tête par creeper chargé");
        assert_eq!(shared.dropped_skulls(), 1);
        assert!(!shared.can_drop_mobs_skull());
        // Un autre creeper chargé garde son propre compteur.
        let other = SharedCreeperSkulls::new();
        assert!(other.try_claim_skull());
        assert!(!other.try_claim_skull());
    }

}
