//! redstone - Noyau redstone Vanilla 1.20.1, **module pur** (sans dépendance
//! au monde du moteur).
//!
//! ## Câblage (fait par l'appelant, hors de ce module)
//!
//! ```ignore
//! redstone::install_block_registry(
//!     crate::minecraft_data::id_by_name,   // nom → id de bloc
//!     crate::minecraft_data::block_name,   // id de bloc → nom
//! );
//! redstone::install_state_accessors(
//!     crate::world::block::property,       // état + nom → valeur
//!     crate::world::block::state_with_over,// état + surcharges → état
//!     crate::world::block::default_state,  // bloc → état par défaut
//! );
//! ```
//!
//! Puis, à 20 Hz :
//! ```ignore
//! redstone::on_neighbor_changed(&mut adapter, &mut ticks, pos); // pose/casse/bascule
//! redstone::tick(&mut adapter, &mut ticks);                     // un tick de jeu
//! let signal = redstone::power_at(&adapter, pos);
//! ```
//! où `adapter` implémente [`RedstoneWorld`] (le monde réel) et `ticks` est la
//! file [`RedstoneTicks`] du monde (même philosophie que le tick planifié des
//! fluides). `RedstoneWorld::schedule_tick` est appelé à chaque planification
//! (hook de notification : l'intégration peut y marquer le chunk sale, la file
//! de référence du module restant `ticks`).
//!
//! ## Composants portés (règles exactes)
//!
//! | Bloc | Règles |
//! |---|---|
//! | Poudre (`RedStoneWireBlock`) | puissance = max(sources directes, poudre voisine − 1) ; une source directe donne 15, décroissance 1/bloc, jamais de remontée ; émission vers le bas toujours, horizontalement seulement vers un côté connecté ; connexions + « stubs » Vanilla ; les poudres n'émettent pas pendant leur propre calcul (`give = false`) |
//! | Torche (`RedstoneTorchBlock`) | au sol : éteinte si le bloc porteur (dessous) émet ; 15 partout sauf vers le bas ; fort vers le haut. Murale : éteinte si le bloc d'accroche (`pos + facing.opposite()`) émet ; 15 partout sauf vers ce bloc (donc aussi vers le bas) ; clignotement 2 ticks ; anti-spam 8 extinctions/60 ticks → brûlée 160 ticks |
//! | Répéteur (`RepeaterBlock`) | délai `delay * 2` (2/4/6/8) ; `locked` par une porte logique latérale ; entrée devant `facing`, sortie derrière |
//! | Comparateur (`ComparatorBlock`) | comparaison/soustraction ; sortie = entrée si côté ≤ entrée, sinon 0 (ou entrée − côté) ; lecture des conteneurs via [`ContainerSignal`] (devant, ou derrière un bloc plein) ; délai 2 ticks |
//! | Levier / Bouton / Plaque | `powered` ; bouton 20 ticks (pierre) / 30 (bois) ; plaque : `TOUCH_AABB` (0,0625..0,9375 × 0..0,25 × 0,0625..0,9375), sensibilité `MOBS` (pierre/blackstone : `LivingEntity`) ou `EVERYTHING` (bois), pondérées or `min(15, n)` / fer `ceil(min(150, n) / 150 * 15)` ; re-vérification 20/10 ticks tant qu'elle émet |
//! | Lampe (`RedstoneLampBlock`) | `lit` = signal reçu > 0 ; allumage immédiat, extinction 4 ticks |
//! | Observateur (`ObserverBlock`) | changement d'état du bloc devant `facing` ⇒ impulsion 2 ticks derrière |
//! | Distributeur/Goutteur (`DispenserBlock`) | `triggered` = signal sur le bloc **ou** au-dessus ; front montant ⇒ tick 4 ticks ⇒ `RedstoneWorld::dispense` (comportements d'items côté `block_entity::dispenser`) |
//! | TNT (`TntBlock`) | signal ⇒ `RedstoneWorld::ignite_tnt` (amorçage `PrimedTnt`) puis retrait du bloc |
//! | Piston (`PistonBaseBlock`) | extension/rétraction différées (tick 2 ticks, `moving_piston` 2 ticks) ; collant ramène toute la **chaîne collée** (`PistonStructureResolver`, slime/honey — slime↔honey ne se collent pas) ; limite 12 blocs (ligne + branches) ; obsidienne/bedrock/blocs à entité refusés ; blocs `DESTROY` détruits ; conflit → piston bloqué |
//! | Détecteur de lumière (`DaylightDetectorBlock`) | `power = clamp(skyLight − skyDarken)` puis cosinus de l'angle du soleil (sauf inversé : `15 − x`) ; tick 20 |
//! | Bloc cible (`TargetBlock`) | impact → `power` 1..15 selon la distance au centre ; décroissance 20 ticks (flèche) / 8 (autre) ; renvoie l'événement [`on_projectile_hit`] |
//! | Bloc de note (`NoteBlock`) | instrument déduit du bloc dessous (tête au-dessus sinon) ; front montant de `powered` → [`RedstoneWorld::note_block_play`] (note 0-24) |
//! | Rails | propulsé : `powered` + propagation 8 blocs le long de `shape` ; détecteur : wagonnet → 15 (fort vers le bas, tick 20) ; activateur : wagonnet → [`RedstoneWorld::activate_minecart`] ; hooks [`on_minecart_pass`], [`powered_rail_at`] |
//! | Cloche (`BellBlock`) | `powered` sur signal, son au front montant ([`RedstoneWorld::bell_ring`]) ; n'émet pas |
//! | Jukebox | signal faible 15 si un disque **joue** (`JukeboxBlock.getSignal` → `isRecordPlaying` via [`RedstoneWorld::jukebox_playing`] ; repli `has_record` par défaut) ; sortie analogique du disque via `ContainerSignal` |
//! | Paratonnerre (`LightningRodBlock`) | impact → 15 pendant 8 ticks, fort vers `facing` ([`lightning_strike`]) |
//! | Fil de déclenchement (`TripWireBlock`/`TripWireHookBlock`) | connexions N/E/S/O, chaîne ≤ 42, `attached`/`powered` des deux crochets, passage de toute entité (`Entity.class` hors spectateurs/`ignoringBlockTriggers`) dans l'AABB du fil (attaché 1/16..2,5/16, sinon 0..8/16) ([`on_entity_cross`]) → 10 ticks, cisailles ([`disarm_tripwire`]) ; crochet : 15 faible partout, fort vers `facing` |
//! | Portes / trappes / portillons (`DoorBlock`, `TrapDoorBlock`, `FenceGateBlock`) | `open`/`powered` suivent le signal ; paire de porte synchronisée ; `in_wall` du portillon ; fer non ouvrable à la main ([`use_openable`]) |
//! | Composteur / chaudron / cadre de portail de l'End / gâteau / ancre de réapparition | sortie analogique directe pour le comparateur (`level`, lave 3 ; cadre : 15 si `eye` ; gâteau : `(7 - bites) * 2` ; cake à bougie : 14 ; ancre : `floor(charge / 4 * 15)`) |
//! | Bureau de lecture (`LecternBlock`) | `powered` → 15 faible / 15 fort vers le bas (`direction == UP`, impulsion 2 ticks) ; sortie analogique = page courante via [`RedstoneWorld::lectern_analog_output`] (0 sans livre) |
//! | Blocs de commande (impulse, chaîne, répétition) | `powered` mis à jour sur voisinage ; front montant → [`RedstoneWorld::command_block_neighbor_changed`] (file `World.command_blocks`, exécution à la phase suivante) ; sortie analogique `successCount` via [`RedstoneWorld::command_block_analog_output`] |
//!
//! ## Simplifications documentées
//!
//! - `moving_piston` est modelé **sans `BlockEntity`** : l'état final vit dans
//!   [`RedstoneTicks`], le bloc temporaire dure 2 ticks puis pose sa tête/bloc
//!   (ou air). Il n'est ni solide ni maillé par le mesher ; le rendu du bloc
//!   déplacé (bloc interpolé + tête) est assuré par `render::piston` /
//!   `render::block_entity` (`PistonHeadRenderer`), et un bloc orphelin est
//!   nettoyé (les chaînes slime/miel sont calculées par
//!   `PistonStructureResolver`, cf. `redstone::piston`) ;
//! - comparateur sans `BlockEntity` : sortie recalculée à la volée, cache
//!   transitoire dans [`RedstoneTicks`] pour la propagation ;
//! - `canSurvive` : la poudre, les torches (sol/murales), les répéteurs/
//!   comparateurs, boutons/leviers et plaques sont cassés avec leur butin
//!   (`drop_block_resources`) et leur voisinage notifié dès que leur support
//!   disparaît (`check_can_survive`) ; les têtes de piston orphelines sont
//!   nettoyées par `PistonHeadBlock.canSurvive` (`piston_head_neighbor_update`) ;
//! - solidité/poussabilité par défaut = heuristique sur les noms de blocs,
//!   surchargeable via les méthodes fournies de [`RedstoneWorld`] ;
//! - les mises à jour de voisinage sont mises en file de travail bornée
//!   (`MAX_CASCADE`) au lieu de la récursion Vanilla (mêmes points fixes) ;
//! - wagonnets non possédés par `World` : l'app publie leurs sondes
//!   (`integration::set_minecart_probes` → `minecart_on_rail`,
//!   `minecart_analog_output`) et appelle `World::redstone_minecart_pass`
//!   (`on_minecart_pass` : rail détecteur alimenté, rail activateur) ; l'effet
//!   de l'activateur (amorçage TNT, entonnoir) reste appliqué par
//!   `Minecart::tick` qui lit `powered` sur le rail ; la forme des rails n'est
//!   toujours pas recalculée (`RailState`) ;
//! - cible/bloc de note : le missile/appelant branche son `onHitBlock` sur
//!   [`on_projectile_hit`] ; l'audio consomme `note_block_play` ;
//! - instrument de note approché par nom de bloc (familles), pas par
//!   `BlockBehaviour.Properties.instrument` ;
//! - heure/météo : l'adaptateur lit l'heure Vanilla poussée par
//!   `App::update_environment` (`environment::time_of_day`,
//!   `DimensionType.timeOfDay`) → `sunAngle = timeOfDay × 2π`, et
//!   `getSkyDarken` par la formule Vanilla (`updateSkyBrightness`, orage non
//!   exposé = 1,0) ; le détecteur de lumière du jour est cliquable
//!   (`World::redstone_cycle_daylight` → `cycle_inverted`) ;
//! - entités des déclencheurs de blocs (plaques de pression, fil de
//!   déclenchement) : le noyau interroge [`RedstoneWorld::entity_contacts`]
//!   (AABB monde + `living`/`spectator`/`ignoring_block_triggers`) et applique
//!   les prédicats Vanilla (`EntitySelector.NO_SPECTATORS`,
//!   `!isIgnoringBlockTriggers()`, `LivingEntity` pour `PressurePlateBlock.
//!   Sensitivity.MOBS`). L'adaptateur `WorldRedstone` expose le joueur
//!   (`block_entity::spawner::player_position`, AABB 0,6 × 1,8) et une liste
//!   thread-local d'entités supplémentaires
//!   ([`integration::set_extra_trigger_entities`]) que l'app publie avant
//!   chaque `World::tick` (mobs vivants, items, armor stands, bateaux,
//!   wagonnets, projectiles ; bat et armure marqueur ignorés comme Vanilla).
//!   `World::tick_redstone` appelle [`process_entity_triggers`]
//!   (`Entity.checkInsideBlocks`) avant les ticks planifiés : chaque AABB
//!   d'entité déclenche les plaques et fils qu'elle recouvre (les plaques
//!   pondérées comptent alors exactement les entités, et les pièges à fil des
//!   temples fonctionnent). Les mondes qui n'implémentent pas
//!   `entity_contacts` (défaut `None`) gardent l'API booléenne historique
//!   [`set_pressure_plate`], [`on_entity_cross`], [`set_entity_present`] et
//!   [`RedstoneWorld::entity_on_tripwire`] ;
//! - le mode spectateur du joueur n'est pas exposé par
//!   `spawner::player_position` : le joueur injecté par l'adaptateur est
//!   toujours considéré non spectateur ;
//! - les sons d'ouverture/fermeture et la poussée d'entités des portes ne sont
//!   pas émis par ce module (l'app garde l'audio/les collisions) ;

mod daylight;
mod dir;
mod dispense;
mod gate;
pub mod integration;
mod misc;
mod note;
mod openable;
pub mod piston;
mod power;
mod props;
mod rail;
mod registry;
mod simple;
mod target;
mod ticks;
mod torch;
mod tripwire;
mod wire;

#[cfg(test)]
mod tests;

pub use daylight::{cycle_inverted, daylight_power, sun_angle_from_day_time, update_daylight};
pub use dir::Dir;
pub use misc::{bell_ring, lightning_strike};
pub use props::install_state_accessors;
pub use rail::{on_minecart_pass, powered_rail_at};
pub use registry::{install_block_registry, Kind};
pub use target::{on_projectile_hit, target_hit_power, TargetHit};
pub use ticks::{MovingPiston, RedstoneTicks, TickPriority};
pub use tripwire::{disarm as disarm_tripwire, on_entity_cross, set_entity_present};

/// Position dans le monde (coordonnées blocs).
pub type Pos = (i32, i32, i32);

/// Boîte englobante monde en `f64` (Vanilla `AABB`), utilisée pour les
/// requêtes d'entités des déclencheurs de blocs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityAabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl EntityAabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self { min, max }
    }

    /// `AABB.intersects` : intersection stricte (deux boîtes qui se touchent
    /// par une face ne se chevauchent pas).
    pub fn intersects(&self, other: &Self) -> bool {
        self.min[0] < other.max[0]
            && self.max[0] > other.min[0]
            && self.min[1] < other.max[1]
            && self.max[1] > other.min[1]
            && self.min[2] < other.max[2]
            && self.max[2] > other.min[2]
    }

    /// `AABB.move(BlockPos)` : boîte locale (dans le bloc) translatée à `pos`.
    pub fn at_block(pos: Pos, min: [f64; 3], max: [f64; 3]) -> Self {
        let (x, y, z) = (pos.0 as f64, pos.1 as f64, pos.2 as f64);
        Self {
            min: [min[0] + x, min[1] + y, min[2] + z],
            max: [max[0] + x, max[1] + y, max[2] + z],
        }
    }
}

/// Entité vue par les déclencheurs de blocs (plaques de pression, fil de
/// déclenchement) : AABB monde + prédicats Vanilla.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityContact {
    /// AABB de collision de l'entité (`Entity.getBoundingBox()`).
    pub aabb: EntityAabb,
    /// `instanceof LivingEntity` (`PressurePlateBlock.Sensitivity.MOBS`).
    pub living: bool,
    /// `Entity.isSpectator()` (`EntitySelector.NO_SPECTATORS`).
    pub spectator: bool,
    /// `Entity.isIgnoringBlockTriggers()` (armure marqueur, chauve-souris,
    /// `Marker`, `Display`, `Interaction` en Vanilla).
    pub ignoring_block_triggers: bool,
}

impl EntityContact {
    /// Entité standard (vivante, non spectatrice, n'ignorant pas les
    /// déclencheurs).
    pub fn new(aabb: EntityAabb, living: bool) -> Self {
        Self {
            aabb,
            living,
            spectator: false,
            ignoring_block_triggers: false,
        }
    }
}

/// Type de wagonnet passant sur un rail (hook `ActivatorRailBlock.onMinecartPass`).
/// Le moteur ne modélise pas encore les entités wagonnet : l'appelant fournit
/// l'information au module via [`RedstoneWorld::minecart_on_rail`] et reçoit
/// l'activation via [`RedstoneWorld::activate_minecart`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MinecartKind {
    /// Wagonnet vide / inconnu.
    Normal,
    /// Wagonnet de TNT (`MinecartTNT` : amorçage).
    Tnt,
    /// Wagonnet de bloc de commande (`MinecartCommandBlock`).
    CommandBlock,
    /// Wagonnet à entonnoir (`MinecartHopper`).
    Hopper,
    /// Wagonnet de spawner (`MinecartSpawner`).
    Spawner,
}

/// Interface **fournie par l'appelant** : sortie analogique d'un conteneur
/// (coffre, four, hopper…), lue par les comparateurs (`getAnalogOutputSignal`).
pub trait ContainerSignal {
    /// Signal 0-15 du conteneur à `pos`, `None` si ce n'est pas un conteneur
    /// (ou s'il n'a pas de sortie comparateur).
    fn analog_output(&self, pos: Pos) -> Option<u8>;
}

/// Abstraction du monde pour le noyau redstone (implémentée par le monde réel
/// et par les tests).
pub trait RedstoneWorld {
    /// État de bloc (ID Prismarine) à `pos` ; air (`0`) si hors du monde.
    fn get_state(&self, pos: Pos) -> u16;

    /// Écrit un état ; renvoie `false` si la position n'est pas chargeable.
    fn set_state(&mut self, pos: Pos, state: u16) -> bool;

    /// Bloc d'un état (`block_of_state`).
    fn block_id(&self, state: u16) -> u16;

    /// Hook de planification : appelé quand le module planifie `pos` dans
    /// `delay` ticks (en plus de l'enfilement dans [`RedstoneTicks`]).
    fn schedule_tick(&mut self, pos: Pos, delay: u8);

    /// Variante priorisée du hook (Vanilla `Level.scheduleTick(pos, block,
    /// delay, priority)`). La priorité est déjà portée par [`RedstoneTicks`] ;
    /// ce hook existe pour une intégration qui voudrait la refléter dans sa
    /// propre file (ou pour les tests). Défaut : délègue à
    /// [`RedstoneWorld::schedule_tick`].
    fn schedule_tick_priority(&mut self, pos: Pos, delay: u8, priority: TickPriority) {
        let _ = priority;
        self.schedule_tick(pos, delay);
    }

    /// Cube plein opaque (`BlockState.isSolidBlock`) : conduction du signal
    /// fort. Défaut : heuristique par nom de bloc (`registry`).
    fn is_solid(&self, state: u16) -> bool {
        registry::default_is_solid(state, self.block_id(state))
    }

    /// Poussable par un piston (`PistonBaseBlock.isPushable`). Défaut :
    /// heuristique par nom (obsidienne, bedrock, blocs à entité…).
    fn is_pushable(&self, state: u16) -> bool {
        registry::default_is_pushable(state, self.block_id(state))
    }

    /// Conteneurs pour les comparateurs (`None` : aucun).
    fn container_signal(&self) -> Option<&dyn ContainerSignal> {
        None
    }

    /// `JukeboxBlock.getSignal` : vrai si un disque **joue** à `pos`
    /// (`JukeboxBlockEntity.isRecordPlaying`, pas seulement `has_record`).
    /// Défaut : état de bloc `has_record` (grilles de test sans block entity).
    fn jukebox_playing(&self, pos: Pos) -> bool {
        props::prop_bool(self.get_state(pos), "has_record").unwrap_or(false)
    }

    /// `LecternBlock.getAnalogOutputSignal` : sortie analogique du bureau de
    /// lecture à `pos` (`LecternBlockEntity.getRedstoneSignal`, dérivée de la
    /// page courante). `None` si le block entity n'est pas lisible (traité
    /// comme 0 par le comparateur). Défaut : aucun bureau (monde de test).
    fn lectern_analog_output(&self, pos: Pos) -> Option<u8> {
        let _ = pos;
        None
    }

    /// `ComparatorBlock.getItemFrame` : sortie analogique du cadre d'objet
    /// occupant la cellule `pos` avec la direction `facing`
    /// (`ItemFrame.getAnalogOutput` = 0 si vide, sinon `rotation % 8 + 1`).
    /// `None` s'il n'y a pas exactement un cadre correspondant (Vanilla :
    /// `list.size() == 1`). Défaut : aucun cadre (monde de test).
    fn item_frame_analog_output(&self, pos: Pos, facing: Dir) -> Option<u8> {
        let _ = (pos, facing);
        None
    }

    /// `DispenserBlock.tick` → `dispenseFrom` : déclenche la distribution du
    /// distributeur/goutteur à `pos` (block entity + comportement d'item côté
    /// intégration). Renvoie `false` si aucun block entity n'a pu être lu.
    /// Défaut : aucun effet (monde de test).
    fn dispense(&mut self, pos: Pos) -> bool {
        let _ = pos;
        false
    }

    /// `TntBlock.explode` : amorce le TNT à `pos` (`PrimedTnt` posé au centre)
    /// et renvoie `true` — le module retire ensuite le bloc. Défaut : aucun
    /// effet (monde de test).
    fn ignite_tnt(&mut self, pos: Pos) -> bool {
        let _ = pos;
        false
    }

    /// Lumière du ciel (0-15) à `pos`, lue par le détecteur de lumière du jour
    /// (`Level.getBrightness(LightLayer.SKY, pos)`). Défaut : 15 (plein jour).
    fn sky_light(&self, pos: Pos) -> u8 {
        let _ = pos;
        15
    }

    /// Assombrissement du ciel (`Level.getSkyDarken`, 0-11), dépend de l'heure
    /// et de la météo. Défaut : 0 (ciel clair).
    fn sky_darken(&self) -> u8 {
        0
    }

    /// Angle du soleil en radians (`Level.getSunAngle(1.0F)`), utilisé par le
    /// détecteur de lumière du jour. Défaut : 0 (zénith). Une intégration qui
    /// possède l'horloge du monde peut renvoyer
    /// [`daylight::sun_angle_from_day_time`].
    fn sun_angle(&self) -> f32 {
        0.0
    }

    /// Hauteur minimale de construction (y local moteur, inclus) pour les
    /// bornes de piston (`PistonBaseBlock.isPushable`). Défaut : aucune
    /// limite (mondes de test).
    fn min_build_y(&self) -> i32 {
        i32::MIN / 2
    }

    /// Hauteur maximale de construction (y local moteur, inclus) pour les
    /// bornes de piston. Défaut : aucune limite (mondes de test).
    fn max_build_y(&self) -> i32 {
        i32::MAX / 2
    }

    /// `PistonBaseBlock.moveBlocks` → `Block.dropResources` d'un bloc détruit
    /// par un piston (`PistonBehavior.DESTROY`), avant sa mise en air.
    /// Défaut : aucun effet.
    fn piston_drop_block(&mut self, pos: Pos, state: u16) {
        let _ = (pos, state);
    }

    /// `BlockState.isFaceSturdy(dir, SupportType.FULL)` du bloc à `pos`
    /// (`canSurvive` des torches murales, boutons/leviers). Défaut : `true`
    /// (monde de test sans formes) ; l'adaptateur réel évalue les formes de
    /// collision (`shape_update::is_face_sturdy`).
    fn supports_face(&self, pos: Pos, dir: Dir) -> bool {
        let _ = (pos, dir);
        true
    }

    /// `BlockState.isFaceSturdy(UP, SupportType.RIGID)` du bloc à `pos`
    /// (`canSupportRigidBlock` : répéteurs, comparateurs, plaques). Défaut :
    /// `true` (monde de test).
    fn supports_rigid(&self, pos: Pos) -> bool {
        let _ = pos;
        true
    }

    /// `Block.canSupportCenter(level, pos, dir)` du bloc à `pos` (torches au
    /// sol, `SupportType.CENTER` avec exclusion des portillons vers le bas).
    /// Défaut : `true` (monde de test).
    fn supports_center(&self, pos: Pos, dir: Dir) -> bool {
        let _ = (pos, dir);
        true
    }

    /// `RedStoneWireBlock.canSurviveOn` : face supérieure rigide OU bloc
    /// `hopper`. Défaut : `true` (monde de test).
    fn supports_wire(&self, pos: Pos) -> bool {
        let _ = pos;
        true
    }

    /// `BaseRailBlock.neighborChanged` → `Block.dropResources` quand un rail
    /// perd son support (ou celui de sa pente ascendante). Défaut : délègue à
    /// [`RedstoneWorld::piston_drop_block`] (même mécanisme de butin).
    fn drop_block_resources(&mut self, pos: Pos, state: u16) {
        self.piston_drop_block(pos, state);
    }

    /// `Block.canSupportRigidBlock(level, pos)` : le bloc à `pos` porte une
    /// face supérieure rigide (rails, `BaseRailBlock.canSurvive`). Défaut :
    /// heuristique [`RedstoneWorld::is_solid`] ; l'adaptateur du monde réel
    /// utilise la forme de collision exacte (`can_support_rigid_block`).
    fn supports_rail(&self, pos: Pos) -> bool {
        let state = self.get_state(pos);
        self.is_solid(state)
    }

    /// Vrai si un wagonnet occupe la case du rail à `pos` (AABB Vanilla :
    /// 0,2 bloc de marge horizontale, 0,2 sous le plafond). Utilisé par le rail
    /// détecteur. Défaut : aucun wagonnet.
    fn minecart_on_rail(&self, pos: Pos) -> bool {
        let _ = pos;
        false
    }

    /// Sortie analogique du wagonnet à `pos` (conteneur/`MinecartCommandBlock`),
    /// lue par le comparateur derrière un rail détecteur. Défaut : aucun.
    fn minecart_analog_output(&self, pos: Pos) -> Option<u8> {
        let _ = pos;
        None
    }

    /// `AbstractMinecart.activateMinecart` : un rail activateur alimenté agit
    /// sur le wagonnet à `pos`. Renvoie `true` si l'activation a eu lieu.
    /// Défaut : aucun effet.
    fn activate_minecart(&mut self, pos: Pos, kind: MinecartKind) -> bool {
        let _ = (pos, kind);
        false
    }

    /// Événement du bloc de note (`NoteBlock.playNote` → `blockEvent`), émis au
    /// front montant de `powered`. `instrument` est le nom Vanilla
    /// (`"harp"`, `"basedrum"`, `"bass"`…) et `note` la note 0-24.
    /// Défaut : aucun effet (pas de câblage audio).
    fn note_block_play(&mut self, pos: Pos, instrument: &'static str, note: u8) {
        let _ = (pos, instrument, note);
    }

    /// Cloche (`BellBlock.attemptToRing`) : sonne quand `powered` passe à vrai
    /// (ou sur [`crate::redstone::bell_ring`]). Défaut : aucun effet.
    fn bell_ring(&mut self, pos: Pos) {
        let _ = pos;
    }

    /// `PistonBaseBlock.triggerEvent` : son `block.piston.extend` /
    /// `block.piston.contract` (volume 0,5, pitch `rand×0.25+0,6` /
    /// `rand×0.15+0,6`) émis à la base du piston après un mouvement réussi.
    /// Défaut : aucun effet (monde de test).
    fn piston_sound(&mut self, pos: Pos, extending: bool) {
        let _ = (pos, extending);
    }

    /// Entités intersectant `area` (`Level.getEntities(null, bounds)` sans
    /// prédicat : le noyau applique ensuite `NO_SPECTATORS` et
    /// `!isIgnoringBlockTriggers()`). Utilisé par les plaques de pression
    /// (`BasePressurePlateBlock.getEntityCount`) et le fil de déclenchement
    /// (`TripWireBlock.checkPressed`).
    ///
    /// `None` = monde sans entités exposées : le module retombe sur l'API
    /// booléenne historique ([`set_pressure_plate`], [`on_entity_cross`],
    /// [`set_entity_present`], [`RedstoneWorld::entity_on_tripwire`]).
    /// Défaut : `None`.
    fn entity_contacts(&self, area: EntityAabb) -> Option<Vec<EntityContact>> {
        let _ = area;
        None
    }

    /// Toutes les entités actuellement exposées aux déclencheurs de blocs
    /// (`entityInside` de `BasePressurePlateBlock` et `TripWireBlock`). Le
    /// noyau parcourt leur AABB et déclenche les plaques/fils recouverts une
    /// fois par tick (phase redstone, avant les ticks planifiés), reproduisant
    /// `Entity.checkInsideBlocks` sans que l'appelant connaisse les blocs.
    ///
    /// Défaut : vide (mondes de test qui pilotent
    /// [`on_entity_cross`]/[`set_entity_present`]).
    fn all_trigger_contacts(&self) -> Vec<EntityContact> {
        Vec::new()
    }

    /// Vrai si une entité (hors `ignoringBlockTriggers`) intersecte l'AABB du
    /// fil de déclenchement à `pos` (`TripWireBlock.checkPressed`). Hook
    /// historique conservé pour les mondes qui n'implémentent pas
    /// [`RedstoneWorld::entity_contacts`] ; l'adaptateur `WorldRedstone`
    /// l'implémente aussi via `entity_contacts` (joueur + entités
    /// supplémentaires).
    /// Défaut : aucune entité (les tests pilotent l'état par
    /// [`on_entity_cross`]/[`set_entity_present`]).
    fn entity_on_tripwire(&self, pos: Pos) -> bool {
        let _ = pos;
        false
    }

    /// `StructureBlock.neighborChanged` : le bloc de structure à `pos` reçoit
    /// `has_signal` (`hasNeighborSignal`) et applique le front montant/descendant
    /// (`setPowered` + `trigger`). Le noyau redstone ne connaît pas le block
    /// entity : l'intégration le met à jour et met l'action en file. Défaut :
    /// aucun effet (monde de test).
    fn structure_block_neighbor_changed(&mut self, pos: Pos, has_signal: bool) {
        let _ = (pos, has_signal);
    }

    /// `CommandBlock.neighborChanged` : `powered` est mis à jour et un front
    /// montant d'un bloc impulse/chaîne/répétition arme son exécution dans le
    /// registre des blocs de commande. Défaut : aucun effet (monde de test).
    fn command_block_neighbor_changed(&mut self, pos: Pos, powered: bool) {
        let _ = (pos, powered);
    }

    /// `CommandBlock.getAnalogOutputSignal` : `CommandBlockEntity.
    /// getCommandBlock().getSuccessCount()` (0-15), lu par les comparateurs.
    /// Défaut : `None` (aucun bloc de commande).
    fn command_block_analog_output(&self, pos: Pos) -> Option<u8> {
        let _ = pos;
        None
    }
}

/// File de travail de la cascade de voisinage : `(cible, source)`.
pub(crate) type Pending = Vec<(Pos, Pos)>;

/// Borne de la cascade de voisinage (garde-fou anti-boucle).
const MAX_CASCADE: usize = 100_000;

/// Vrai si le module est câblé (registre de blocs + accesseurs d'états).
pub(crate) fn ready() -> bool {
    registry::installed() && props::available()
}

/// `Entity.checkInsideBlocks` pour les déclencheurs redstone : parcourt l'AABB
/// de chaque entité exposée ([`RedstoneWorld::all_trigger_contacts`]) et
/// appelle `entityInside` sur les plaques de pression
/// ([`pressure_plate_entity_inside`]) et les fils de déclenchement
/// ([`on_entity_cross`]) recouverts. À appeler une fois par tick avant
/// [`tick`].
pub fn process_entity_triggers(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks) {
    if !ready() {
        return;
    }
    let contacts = world.all_trigger_contacts();
    if contacts.is_empty() {
        return;
    }
    // Déduplication O(1) tout en gardant l'ordre de première apparition
    // (les appels `entityInside` planifient des ticks dans cet ordre) : un
    // `Vec::contains` quadratique coûtait O(entités × cellules × positions)
    // dès que beaucoup de mobs partagent les mêmes blocs (fermes, villages).
    let mut positions: Vec<Pos> = Vec::with_capacity(contacts.len());
    let mut seen: crate::world::world::PosSet =
        crate::world::world::PosSet::with_capacity_and_hasher(
            contacts.len(),
            Default::default(),
        );
    for contact in &contacts {
        if contact.spectator || contact.ignoring_block_triggers {
            continue;
        }
        // `Entity.checkInsideBlocks` : bornes décalées de 1e-7 puis `floor`.
        let min_x = (contact.aabb.min[0] + 1.0e-7).floor() as i32;
        let min_y = (contact.aabb.min[1] + 1.0e-7).floor() as i32;
        let min_z = (contact.aabb.min[2] + 1.0e-7).floor() as i32;
        let max_x = (contact.aabb.max[0] - 1.0e-7).floor() as i32;
        let max_y = (contact.aabb.max[1] - 1.0e-7).floor() as i32;
        let max_z = (contact.aabb.max[2] - 1.0e-7).floor() as i32;
        // Garde-fou : une AABB dégénérée/absurde ne doit pas balayer le monde.
        if max_x - min_x > 16 || max_y - min_y > 16 || max_z - min_z > 16 {
            continue;
        }
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let pos = (x, y, z);
                    if seen.insert(pos) {
                        positions.push(pos);
                    }
                }
            }
        }
    }
    for pos in positions {
        let state = world.get_state(pos);
        match registry::kind(world.block_id(state)) {
            Kind::Plate => {
                let _ = pressure_plate_entity_inside(world, ticks, pos);
            }
            Kind::Tripwire => {
                let _ = on_entity_cross(world, ticks, pos);
            }
            _ => {}
        }
    }
}

/// Un tick redstone (à appeler à 20 Hz, après les autres systèmes de tick).
///
/// Traite les ticks planifiés échus puis draine la cascade de voisinage.
pub fn tick(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks) {
    let due = ticks.take_due();
    if !ready() {
        return;
    }
    let mut pending = Pending::new();
    for pos in due {
        scheduled_tick(world, ticks, &mut pending, pos);
    }
    flush(world, ticks, &mut pending);
}

/// À appeler quand le bloc/état à `pos` vient de changer (pose, casse,
/// bascule, conteneur modifié) : recalcule la poudre autour, allume/éteint
/// torches, portes logiques, lampes, pistons et observateurs concernés.
pub fn on_neighbor_changed(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) {
    if !ready() {
        return;
    }
    let mut pending = Pending::new();
    pending.push((pos, pos));
    notify_neighbors(&mut pending, pos);
    flush(world, ticks, &mut pending);
}

/// Notifie **un** bloc `pos` qu'un voisin `source` a changé
/// (`Level.neighborChanged(stateAtPos, pos, sourceBlock, source, ...)`), sans
/// toucher aux autres voisins. Utilisé pour
/// `Level.updateNeighbourForOutputSignal` (cadres d'objet → comparateur).
pub fn neighbor_changed(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    source: Pos,
) {
    if !ready() {
        return;
    }
    let mut pending = Pending::new();
    pending.push((pos, source));
    flush(world, ticks, &mut pending);
}

/// Signal faible émis par le bloc à `pos` vers `dir`
/// (`BlockState.getSignal` / `SignalGetter.getSignal`), sans propagation.
pub fn signal_toward(world: &impl RedstoneWorld, pos: Pos, dir: Dir) -> u8 {
    if !ready() {
        return 0;
    }
    power::weak_power(world, pos, dir, true)
}

/// Puissance redstone à `pos` : la puissance portée par une poudre de redstone
/// (propriété `power`), sinon la puissance **reçue** (0-15).
pub fn power_at(world: &impl RedstoneWorld, pos: Pos) -> u8 {
    if !ready() {
        return 0;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) == Kind::Wire {
        props::prop_u8(state, "power").unwrap_or(0)
    } else {
        power::received_power(world, pos, true)
    }
}

/// Bascule un levier (`false` si ce n'est pas un levier).
pub fn toggle_lever(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> bool {
    if !ready() {
        return false;
    }
    let mut pending = Pending::new();
    let toggled = simple::lever_toggle(world, &mut pending, pos);
    flush(world, ticks, &mut pending);
    toggled
}

/// Presse un bouton (`false` si ce n'est pas un bouton ou s'il est déjà
/// pressé). Planifie la relâche : 20 ticks (pierre) / 30 (bois).
pub fn press_button(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> bool {
    if !ready() {
        return false;
    }
    let mut pending = Pending::new();
    let pressed = simple::press_button(world, ticks, &mut pending, pos);
    flush(world, ticks, &mut pending);
    pressed
}

/// Presse/relâche une plaque de pression **manuellement** (API historique
/// équivalente à un forçage d'état immédiat ; `true` sature les plaques
/// pondérées à 15 et planifie la re-vérification 20/10 ticks).
///
/// Le chemin Vanilla par entités (`BasePressurePlateBlock.entityInside` /
/// `tick`) est [`pressure_plate_entity_inside`] + le tick planifié, qui lit
/// [`RedstoneWorld::entity_contacts`] quand le monde l'expose (et retombe sur
/// cette API booléenne sinon, cf. `plate_scheduled_tick`).
pub fn set_pressure_plate(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    pressed: bool,
) -> bool {
    if !ready() {
        return false;
    }
    let mut pending = Pending::new();
    let ok = simple::set_pressure_plate(world, ticks, &mut pending, pos, pressed);
    flush(world, ticks, &mut pending);
    ok
}

/// `BasePressurePlateBlock.entityInside` : une entité contacte la plaque à
/// `pos`. Ne fait rien si la plaque émet déjà un signal (`getSignalForState !=
/// 0`) ; sinon `checkPressed` recompte les entités dans `TOUCH_AABB`
/// (`entity_contacts`), écrit le signal exact (`powered` 15/0 ou `power`
/// pondéré), notifie le voisinage (plaque + bloc dessous) et planifie la
/// re-vérification (20/10 ticks). Renvoie `false` si `pos` n'est pas une
/// plaque. Sans `entity_contacts` (monde de test historique), retombe sur le
/// forçage booléen `set_pressure_plate(pressed = true)`.
pub fn pressure_plate_entity_inside(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> bool {
    if !ready() {
        return false;
    }
    let mut pending = Pending::new();
    let ok = simple::pressure_plate_entity_inside(world, ticks, &mut pending, pos);
    flush(world, ticks, &mut pending);
    ok
}

/// Interaction à la main d'une porte/trappe/portillon (`use`) : bascule
/// `open` sans toucher `powered` ; `false` pour le fer (ou un autre bloc).
pub fn use_openable(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> bool {
    if !ready() {
        return false;
    }
    openable::hand_use(world, ticks, pos)
}

/// Interaction à la main d'un **bloc de note** (`NoteBlock.use`/`attack`) :
/// recalcul de l'instrument, cycle de `note` si `cycle`, écriture de l'état et
/// lecture (`pending_note_blocks`). Renvoie `(note, instrument)` ou `None`.
pub fn note_block_use(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    cycle: bool,
) -> Option<(u8, &'static str)> {
    if !ready() {
        return None;
    }
    let mut pending = Pending::new();
    let result = note::manual_use(world, &mut pending, pos, cycle);
    if result.is_some() {
        flush(world, ticks, &mut pending);
    }
    result
}

/// Interaction à la main d'un **répéteur** (`RepeaterBlock.use`) : cycle du
/// délai 1→2→3→4→1. Renvoie `false` si le bloc n'est pas un répéteur.
pub fn repeater_use(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> bool {
    if !ready() {
        return false;
    }
    let mut pending = Pending::new();
    let ok = gate::repeater_use(world, &mut pending, pos);
    flush(world, ticks, &mut pending);
    ok
}

/// Interaction à la main d'un **comparateur** (`ComparatorBlock.use`) : cycle
/// `compare` ↔ `subtract`, rafraîchit la sortie. Renvoie `Some(subtract)` ou
/// `None` si ce n'est pas un comparateur.
pub fn comparator_use(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> Option<bool> {
    if !ready() {
        return None;
    }
    let mut pending = Pending::new();
    let result = gate::comparator_use(world, ticks, &mut pending, pos);
    if result.is_some() {
        flush(world, ticks, &mut pending);
    }
    result
}

/// Planifie un tick via la file du module, puis notifie le monde.
pub(crate) fn schedule(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    delay: u8,
) -> bool {
    schedule_priority(world, ticks, pos, delay, TickPriority::Normal)
}

/// Planifie un tick priorisé (Vanilla `scheduleTick(pos, block, delay,
/// priority)`), puis notifie le hook de l'intégration.
pub(crate) fn schedule_priority(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    delay: u8,
    priority: TickPriority,
) -> bool {
    let scheduled = ticks.schedule_with_priority(pos, delay, priority);
    if scheduled {
        world.schedule_tick_priority(pos, delay, priority);
    }
    scheduled
}

/// Écrit un état (si différent) puis met les 6 voisins en file de cascade.
pub(crate) fn set_state_notify(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) -> bool {
    if world.get_state(pos) == state {
        return false;
    }
    if world.set_state(pos, state) {
        notify_neighbors(pending, pos);
        true
    } else {
        false
    }
}

/// Met les 6 voisins de `pos` en file (source = `pos`).
pub(crate) fn notify_neighbors(pending: &mut Pending, pos: Pos) {
    for dir in Dir::ALL {
        pending.push((dir::offset(pos, dir), pos));
    }
}

/// Écrit un état (si différent) puis met en file le voisinage 3×3×3 **sans les
/// coins** (Vanilla `updateNeighborsAlways` sur `pos` et ses 6 voisins) —
/// utilisé par la poudre de redstone.
pub(crate) fn set_state_notify_around(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) -> bool {
    if set_state_notify(world, pending, pos, state) {
        for dir in Dir::ALL {
            notify_neighbors(pending, dir::offset(pos, dir));
        }
        true
    } else {
        false
    }
}

/// `canSurvive` des composants redstone dont le support a pu disparaître
/// (Vanilla `neighborChanged`/`updateShape` → `dropResources` + retrait) :
/// poudre (face UP ou hopper dessous), torche au sol (`canSupportCenter`),
/// torche murale (face `facing` du bloc d'accroche), répéteur/comparateur
/// (support rigide dessous), bouton/levier (face `connected` du support),
/// plaque (rigide OU centre dessous).
///
/// Renvoie `true` si le bloc a été cassé (avec son butin via
/// [`RedstoneWorld::drop_block_resources`]) et son voisinage notifié.
fn check_can_survive(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) -> bool {
    let kind = registry::kind(world.block_id(state));
    let alive = match kind {
        Kind::Wire => world.supports_wire(dir::offset(pos, Dir::Down)),
        Kind::Torch => world.supports_center(dir::offset(pos, Dir::Down), Dir::Up),
        Kind::WallTorch => match props::prop_dir(state, "facing") {
            Some(facing) => world.supports_face(dir::offset(pos, facing.opposite()), facing),
            None => true,
        },
        Kind::Repeater | Kind::Comparator => world.supports_rigid(dir::offset(pos, Dir::Down)),
        Kind::Lever | Kind::Button => match power::wall_mounted_direction(state) {
            Some(dir) => world.supports_face(dir::offset(pos, dir.opposite()), dir),
            None => true,
        },
        Kind::Plate => {
            let below = dir::offset(pos, Dir::Down);
            world.supports_rigid(below) || world.supports_center(below, Dir::Up)
        }
        _ => true,
    };
    if alive {
        return false;
    }
    world.drop_block_resources(pos, state);
    set_state_notify_around(world, pending, pos, props::default_state(0));
    true
}

/// Réaction d'un bloc à un changement de voisinage (`neighborUpdate`).
fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    source: Pos,
) {
    let state = world.get_state(pos);
    if check_can_survive(world, pending, pos, state) {
        return;
    }
    match registry::kind(world.block_id(state)) {
        Kind::Wire => wire::neighbor_update(world, pending, pos, state),
        Kind::Torch | Kind::WallTorch => torch::neighbor_update(world, ticks, pos, state),
        Kind::Repeater => gate::repeater_neighbor_update(world, ticks, pending, pos, state, source),
        Kind::Comparator => gate::comparator_neighbor_update(world, ticks, pos, state, source),
        Kind::Observer => {
            simple::observer_neighbor_update(world, ticks, pending, pos, state, source)
        }
        Kind::Lamp => simple::lamp_neighbor_update(world, ticks, pending, pos, state),
        Kind::Piston | Kind::StickyPiston => piston::neighbor_update(world, ticks, pos, state),
        Kind::PistonHead => piston::piston_head_neighbor_update(world, pending, pos, state),
        Kind::Dispenser | Kind::Dropper => {
            dispense::dispenser_neighbor_update(world, ticks, pending, pos, state)
        }
        Kind::Tnt => dispense::tnt_neighbor_update(world, pending, pos),
        Kind::DaylightDetector => daylight::neighbor_update(world, ticks, pending, pos, state),
        Kind::NoteBlock => note::neighbor_update(world, pending, pos, state),
        Kind::Rail | Kind::PoweredRail | Kind::DetectorRail | Kind::ActivatorRail => {
            rail::rail_neighbor_update(world, ticks, pending, pos, state, Some(source))
        }
        Kind::Bell => misc::bell_neighbor_update(world, pending, pos, state),
        Kind::Hopper => simple::hopper_neighbor_update(world, pending, pos, state),
        Kind::Target => target::neighbor_update(world, ticks, pending, pos, state, source),
        Kind::LightningRod => {
            misc::lightning_neighbor_update(world, ticks, pending, pos, state, source)
        }
        Kind::Tripwire | Kind::TripwireHook => {
            tripwire::neighbor_update(world, ticks, pending, pos, state)
        }
        Kind::Door | Kind::Trapdoor | Kind::FenceGate => {
            openable::neighbor_update(world, ticks, pending, pos, state)
        }
        Kind::CommandBlock => {
            let signal = power::is_receiving_power(world, pos);
            world.command_block_neighbor_changed(pos, signal);
        }
        Kind::StructureBlock => {
            let signal = power::is_receiving_power(world, pos);
            world.structure_block_neighbor_changed(pos, signal);
        }
        _ => {}
    }
}

/// Traitement d'un tick planifié échu (`scheduledTick`).
fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    match registry::kind(world.block_id(state)) {
        Kind::Torch | Kind::WallTorch => torch::scheduled_tick(world, ticks, pending, pos),
        Kind::Repeater => gate::repeater_scheduled_tick(world, ticks, pending, pos),
        Kind::Comparator => gate::comparator_scheduled_tick(world, ticks, pending, pos),
        Kind::Observer => simple::observer_scheduled_tick(world, ticks, pending, pos),
        Kind::Piston | Kind::StickyPiston => piston::scheduled_tick(world, ticks, pending, pos),
        Kind::MovingPiston => piston::moving_tick(world, ticks, pending, pos),
        Kind::Lamp => simple::lamp_scheduled_tick(world, pending, pos),
        Kind::Button => simple::button_scheduled_tick(world, pending, pos),
        Kind::Plate => simple::plate_scheduled_tick(world, ticks, pending, pos),
        Kind::Dispenser | Kind::Dropper => dispense::dispenser_scheduled_tick(world, pos),
        Kind::DaylightDetector => daylight::scheduled_tick(world, ticks, pending, pos),
        Kind::Target => target::scheduled_tick(world, pending, pos),
        Kind::DetectorRail => rail::detector_scheduled_tick(world, ticks, pending, pos),
        Kind::LightningRod => misc::scheduled_lightning_rod(world, pending, pos),
        Kind::Tripwire | Kind::TripwireHook => tripwire::scheduled_tick(world, ticks, pending, pos),
        _ => {}
    }
}

/// Draine la file de travail jusqu'au point fixe (borné par `MAX_CASCADE`).
fn flush(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pending: &mut Pending) {
    let mut budget = MAX_CASCADE;
    while let Some((pos, source)) = pending.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        neighbor_update(world, ticks, pending, pos, source);
    }
}
