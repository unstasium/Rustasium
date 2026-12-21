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
//! | Levier / Bouton / Plaque | `powered` ; bouton 20 ticks (pierre) / 30 (bois) ; plaque immédiate, re-vérifiée tant que pressée (20/10 ticks) |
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
//! | Jukebox | signal faible 15 si `has_record` (approximation de `isRecordPlaying`) |
//! | Paratonnerre (`LightningRodBlock`) | impact → 15 pendant 8 ticks, fort vers `facing` ([`lightning_strike`]) |
//! | Fil de déclenchement (`TripWireBlock`/`TripWireHookBlock`) | connexions N/E/S/O, chaîne ≤ 42, `attached`/`powered` des deux crochets, passage d'entité ([`on_entity_cross`]) → 10 ticks, cisailles ([`disarm_tripwire`]) ; crochet : 15 faible partout, fort vers `facing` |
//! | Portes / trappes / portillons (`DoorBlock`, `TrapDoorBlock`, `FenceGateBlock`) | `open`/`powered` suivent le signal ; paire de porte synchronisée ; `in_wall` du portillon ; fer non ouvrable à la main ([`use_openable`]) |
//! | Composteur / chaudron | sortie analogique directe pour le comparateur (`level`, lave 3) |
//! | Bureau de lecture (`LecternBlock`) | `powered` → 15 faible / 15 fort vers le haut (impulsion 2 ticks) ; sortie analogique = page courante via [`RedstoneWorld::lectern_analog_output`] (0 sans livre) |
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
//! - pas de `canPlaceAt` (une poudre/torche sans support n'est pas cassée) ;
//! - les têtes de piston posées par une extension ne sont pas « cassées » si
//!   le piston disparaît ;
//! - solidité/poussabilité par défaut = heuristique sur les noms de blocs,
//!   surchargeable via les méthodes fournies de [`RedstoneWorld`] ;
//! - les mises à jour de voisinage sont mises en file de travail bornée
//!   (`MAX_CASCADE`) au lieu de la récursion Vanilla (mêmes points fixes) ;
//! - wagonnets non modélisés comme entités : l'appelant fournit leur présence
//!   (`minecart_on_rail`) et reçoit les activations (`activate_minecart`) ; la
//!   forme des rails n'est pas recalculée (`RailState`) ;
//! - cible/bloc de note : le missile/appelant branche son `onHitBlock` sur
//!   [`on_projectile_hit`] ; l'audio consomme `note_block_play` ;
//! - instrument de note approché par nom de bloc (familles), pas par
//!   `BlockBehaviour.Properties.instrument` ;
//! - `World` n'ayant pas d'horloge, l'intégration dérive l'angle du soleil du
//!   thread-local jour/nuit (`environment::set_daytime`) ; l'heure fine
//!   (`sun_angle_from_day_time`) est prête pour une horloge de monde ;
//! - entités : le fil de déclenchement n'a qu'un hook
//!   [`RedstoneWorld::entity_on_tripwire`] ; l'intégration y branche le joueur
//!   (`block_entity::spawner::player_position`), les mobs restent à câbler.
//!   Sans entité, `on_entity_cross`/`set_entity_present` pilotent l'impulsion ;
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

    /// Vrai si une entité (hors `ignoringBlockTriggers`) intersecte l'AABB du
    /// fil de déclenchement à `pos` (`TripWireBlock.checkPressed`). Le monde
    /// réel y branche au moins le joueur ; les mobs peuvent l'étendre.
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

/// Presse/relâche une plaque de pression (immédiat). Les plaques pondérées
/// reçoivent 15/0 ; pour un signal analogique exact, écrire l'état `power`
/// puis appeler [`on_neighbor_changed`].
///
/// Écart documenté : Vanilla calcule `ceil(min(maxWeight, nbEntités) /
/// maxWeight * 15)` (`WeightedPressurePlateBlock.getSignalStrength`) ; cette
/// API booléenne ne reçoit pas le nombre d'entités et sature donc les plaques
/// pondérées à 15. Le chemin exact est l'écriture directe de `power`.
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

/// Réaction d'un bloc à un changement de voisinage (`neighborUpdate`).
fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    source: Pos,
) {
    let state = world.get_state(pos);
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
        Kind::Dispenser | Kind::Dropper => {
            dispense::dispenser_neighbor_update(world, ticks, pending, pos, state)
        }
        Kind::Tnt => dispense::tnt_neighbor_update(world, pending, pos),
        Kind::DaylightDetector => daylight::neighbor_update(world, ticks, pending, pos, state),
        Kind::NoteBlock => note::neighbor_update(world, pending, pos, state),
        Kind::PoweredRail | Kind::ActivatorRail => {
            rail::powered_neighbor_update(world, pending, pos, state)
        }
        Kind::DetectorRail => rail::detector_neighbor_update(world, ticks, pending, pos, state),
        Kind::Bell => misc::bell_neighbor_update(world, pending, pos, state),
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
        Kind::Plate => simple::plate_scheduled_tick(world, ticks, pos),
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
