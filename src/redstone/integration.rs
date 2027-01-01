// redstone/integration.rs — Adaptateur `World` ↔ redstone (câblage moteur).
//
// Le module `redstone` est **pur** : il ne connaît du monde que le trait
// [`RedstoneWorld`]. Cet adaptateur le branche sur le `World` du moteur
// (états par `get_state_world`/`set_state_world`) et **collecte les chunks
// touchés** par un changement d'état afin que l'appelant demande leur
// re-maillage (`AsyncMesher::request_mesh`).
//
// C'est aussi ici que vivent les **hooks moteur** du noyau :
//   · `dispense` → `block_entity::dispenser::dispense_from` (block entity
//     9 slots + comportement d'item) ;
//   · `ignite_tnt` → `block_entity::tnt::prime_at` (`PrimedTnt`) ;
//   · `container_signal` → `block_entity::container_signal_at`
//     (`AbstractContainerMenu.getRedstoneSignalFromContainer`) : les
//     comparateurs lisent enfin les conteneurs du monde réel ;
//   · `entity_contacts`/`all_trigger_contacts` → joueur
//     (`block_entity::spawner::player_position`, AABB 0,6 × 1,8) + entités
//     supplémentaires thread-local ([`set_extra_trigger_entities`]) publiées
//     par `App::publish_redstone_entity_snapshots` avant chaque `World::tick`
//     (mobs, items, armures, bateaux, wagonnets, projectiles) : plaques de
//     pression et fil de déclenchement ;
//   · `minecart_on_rail`/`minecart_analog_output` → sondes de wagonnets
//     thread-local ([`set_minecart_probes`]) ; `World::redstone_minecart_pass`
//     branche `on_minecart_pass` sur les rails détecteurs/activateurs ;
//   · `item_frame_analog_output` → sondes de cadres d'objet thread-local
//     ([`set_item_frame_probes`]) : un comparateur derrière un bloc plein lit
//     le cadre de même direction dans la cellule au-delà
//     (`ComparatorBlock.getItemFrame`).
use std::cell::RefCell;

use super::{ContainerSignal, EntityAabb, EntityContact, Pos, RedstoneWorld};
use crate::world::world::World;

/// Vue redstone d'un monde + chunks modifiés (à re-mailler par l'appelant).
pub struct WorldRedstone<'a> {
    pub world: &'a mut World,
    /// Chunks dont un état a changé pendant l'appel (dédupliqués).
    pub dirty: Vec<(i32, i32)>,
}

impl<'a> WorldRedstone<'a> {
    pub fn new(world: &'a mut World) -> Self {
        Self {
            world,
            dirty: Vec::new(),
        }
    }

    /// Marque le chunk de `pos` (et les voisins sur frontière, comme les
    /// éditions de blocs) — le mesher ne re-maillera que ce qui a bougé.
    fn mark(&mut self, pos: Pos) {
        let cx = pos.0.div_euclid(16);
        let cz = pos.2.div_euclid(16);
        if !self.dirty.contains(&(cx, cz)) {
            self.dirty.push((cx, cz));
        }
    }
}

thread_local! {
    /// Entités supplémentaires vues par les déclencheurs de blocs (mobs,
    /// items, armures, wagonnets, projectiles…). Le joueur est ajouté
    /// séparément depuis `spawner::player_position` : ne pas le dupliquer ici.
    static EXTRA_TRIGGER_ENTITIES: RefCell<Vec<EntityContact>> = RefCell::new(Vec::new());
    /// Instantané des wagonnets exposés au noyau redstone (`minecart_on_rail`,
    /// `minecart_analog_output`) : le `World` ne possède pas les entités, elles
    /// vivent dans `App`.
    static MINECART_PROBES: RefCell<Vec<MinecartProbe>> = RefCell::new(Vec::new());
    /// Instantané des cadres d'objet exposés aux comparateurs
    /// (`ComparatorBlock.getItemFrame` / `ItemFrame.getAnalogOutput`) : les
    /// décorations vivent dans `App::worlds`, pas dans `World`.
    static ITEM_FRAME_PROBES: RefCell<Vec<ItemFrameProbe>> = RefCell::new(Vec::new());
}

/// Instantané d'un cadre d'objet vu par les comparateurs : cellule occupée
/// (`ItemFrame.pos`), direction (`Facing`) et sortie analogique
/// (`ItemFrame.getAnalogOutput` : 0 vide, sinon `rotation % 8 + 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemFrameProbe {
    pub pos: Pos,
    pub dir: super::Dir,
    pub output: u8,
}

/// Instantané d'un wagonnet vu par les rails détecteurs/activateurs
/// (`DetectorRailBlock`/`ActivatorRailBlock`). Construit par l'app depuis
/// `world::vehicle::Minecart`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinecartProbe {
    /// AABB de l'entité (`EntityType.MINECART` : 0,98 × 0,7).
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    /// Type Vanilla (TNT, entonnoir, bloc de commande…).
    pub kind: super::MinecartKind,
    /// Sortie analogique du wagonnet-conteneur (`getComparatorOutput`), 0..=15.
    pub analog_output: Option<u8>,
}

impl MinecartProbe {
    /// Construit la sonde d'un wagonnet à `position` (pieds), largeur 0,98 et
    /// hauteur 0,7 Vanilla (`EntityType.MINECART.sized(0.98F, 0.7F)`).
    pub fn new(
        position: [f32; 3],
        kind: super::MinecartKind,
        analog_output: Option<u8>,
    ) -> Self {
        let half = 0.98 * 0.5;
        Self {
            aabb_min: [position[0] - half, position[1], position[2] - half],
            aabb_max: [position[0] + half, position[1] + 0.7, position[2] + half],
            kind,
            analog_output,
        }
    }
}

/// Remplace la liste thread-local des entités supplémentaires exposées aux
/// plaques de pression et au fil de déclenchement (`RedstoneWorld::
/// entity_contacts`, `all_trigger_contacts`). L'app y publie un instantané des
/// mobs, items, armures, wagonnets, bateaux et projectiles de la dimension
/// courante avant chaque tick du monde (le joueur vient de
/// `spawner::player_position`).
pub fn set_extra_trigger_entities(entities: Vec<EntityContact>) {
    EXTRA_TRIGGER_ENTITIES.with(|slot| *slot.borrow_mut() = entities);
}

/// Vide la liste thread-local des entités supplémentaires.
pub fn clear_extra_trigger_entities() {
    EXTRA_TRIGGER_ENTITIES.with(|slot| slot.borrow_mut().clear());
}

/// Remplace l'instantané thread-local des wagonnets (rails détecteurs et
/// activateurs).
pub fn set_minecart_probes(probes: Vec<MinecartProbe>) {
    MINECART_PROBES.with(|slot| *slot.borrow_mut() = probes);
}

/// Vide l'instantané thread-local des wagonnets.
pub fn clear_minecart_probes() {
    MINECART_PROBES.with(|slot| slot.borrow_mut().clear());
}

/// Remplace l'instantané thread-local des cadres d'objet (comparateurs).
pub fn set_item_frame_probes(probes: Vec<ItemFrameProbe>) {
    ITEM_FRAME_PROBES.with(|slot| *slot.borrow_mut() = probes);
}

/// Vide l'instantané thread-local des cadres d'objet.
pub fn clear_item_frame_probes() {
    ITEM_FRAME_PROBES.with(|slot| slot.borrow_mut().clear());
}

fn gen_dir(dir: super::Dir) -> crate::world::gen::block_predicate::Dir {
    use crate::world::gen::block_predicate::Dir as G;
    match dir {
        super::Dir::Down => G::Down,
        super::Dir::Up => G::Up,
        super::Dir::North => G::North,
        super::Dir::South => G::South,
        super::Dir::West => G::West,
        super::Dir::East => G::East,
    }
}

impl<'a> RedstoneWorld for WorldRedstone<'a> {
    fn get_state(&self, pos: Pos) -> u16 {
        self.world.get_state_world(pos.0, pos.1, pos.2)
    }

    fn supports_rail(&self, pos: Pos) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        crate::world::gen::shape_update::can_support_rigid_block(state)
    }

    fn supports_face(&self, pos: Pos, dir: super::Dir) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        crate::world::gen::shape_update::is_face_sturdy(state, gen_dir(dir))
    }

    fn supports_rigid(&self, pos: Pos) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        crate::world::gen::shape_update::is_face_rigid(
            state,
            crate::world::gen::block_predicate::Dir::Up,
        )
    }

    fn supports_center(&self, pos: Pos, dir: super::Dir) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        crate::world::gen::shape_update::can_support_center_state(state, gen_dir(dir))
    }

    fn supports_wire(&self, pos: Pos) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        if crate::minecraft_data::block_name(crate::world::block::block_of_state(state)) == "hopper" {
            return true;
        }
        crate::world::gen::shape_update::is_face_sturdy(
            state,
            crate::world::gen::block_predicate::Dir::Up,
        )
    }

    fn note_block_play(&mut self, pos: Pos, instrument: &'static str, note: u8) {
        // `NoteBlock.playNote` : `gameEvent(GameEvent.NOTE_BLOCK_PLAY, pos)`
        // est émis avant `triggerEvent`, même si le son personnalisé échoue.
        crate::world::game_event::emit(
            self.world,
            crate::world::game_event::GameEvent::NoteBlockPlay,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            crate::world::game_event::GameEventContext::new(false, None),
        );
        if instrument == "custom_head" {
            // `NoteBlock.triggerEvent` → `getCustomSoundId` : lit
            // `SkullBlockEntity.getNoteBlockSound` sur la tête au-dessus ;
            // absent (ou block entity non-tête) → `return false`, silence.
            if let Some(crate::world::block_entity::BlockEntity::Skull(skull)) =
                crate::world::block_entity::get((pos.0, pos.1 + 1, pos.2))
            {
                if let Some(sound) = skull.note_block_sound {
                    if !sound.is_empty() {
                        self.world.pending_note_block_custom.push((pos, sound));
                    }
                }
            }
            return;
        }
        self.world.pending_note_blocks.push((pos, instrument, note));
    }

    fn bell_ring(&mut self, pos: Pos) {
        // `BellBlock.attemptToRing(..., null)` : direction = `FACING` du bloc.
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        let face = match crate::world::block::property(state, "facing") {
            Some("south") => crate::world::chunk::Face::South,
            Some("west") => crate::world::chunk::Face::West,
            Some("east") => crate::world::chunk::Face::East,
            _ => crate::world::chunk::Face::North,
        };
        crate::world::block_entity::bell::ring_at(self.world, pos, face);
        self.world.pending_bells.push(pos);
    }

    fn min_build_y(&self) -> i32 {
        0
    }

    fn max_build_y(&self) -> i32 {
        self.world.dimension.height() - 1
    }

    fn piston_drop_block(&mut self, pos: Pos, state: u16) {
        self.world.pending_piston_drops.push((pos, state));
    }

    fn piston_sound(&mut self, pos: Pos, extending: bool) {
        self.world.pending_piston_events.push((pos, extending));
    }

    fn set_state(&mut self, pos: Pos, state: u16) -> bool {
        self.world.set_state_world(pos.0, pos.1, pos.2, state);
        self.mark(pos);
        true
    }

    fn block_id(&self, state: u16) -> u16 {
        crate::world::block::block_of_state(state)
    }

    fn schedule_tick(&mut self, _pos: Pos, _delay: u8) {
        // Les ticks redstone (répéteurs, torches, lampes, observateurs) sont
        // portés par la file `RedstoneTicks` du module, consommée à 20 Hz :
        // rien à planifier côté monde. Ce hook existe pour une intégration qui
        // voudrait sa propre file (ou marquer le chunk sale).
    }

    fn container_signal(&self) -> Option<&dyn ContainerSignal> {
        Some(self)
    }

    fn lectern_analog_output(&self, pos: Pos) -> Option<u8> {
        crate::world::block_entity::lectern::signal_at(pos)
    }

    fn item_frame_analog_output(&self, pos: Pos, facing: super::Dir) -> Option<u8> {
        // `ComparatorBlock.getItemFrame` : un seul cadre de cette direction
        // dans la cellule ; plusieurs cadres → `null` (`list.size() == 1`).
        ITEM_FRAME_PROBES.with(|slot| {
            let mut found = None;
            let mut count = 0usize;
            for probe in slot.borrow().iter() {
                if probe.pos == pos && probe.dir == facing {
                    count += 1;
                    found = Some(probe.output.min(15));
                }
            }
            (count == 1).then_some(found).flatten()
        })
    }

    fn jukebox_playing(&self, pos: Pos) -> bool {
        match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::Jukebox(j)) => {
                j.is_record_playing()
            }
            _ => crate::world::block::property(
                self.world.get_state_world(pos.0, pos.1, pos.2),
                "has_record",
            ) == Some("true"),
        }
    }

    /// Lumière du ciel Vanilla au niveau du détecteur
    /// (`Level.getBrightness(LightLayer.SKY, pos)`), lue sur le chunk sans
    /// provoquer de recalcul. Hors chunk chargé : 15 (ciel ouvert).
    ///
    /// L'heure (`sun_angle`) et la météo (`sky_darken`) restent aux valeurs par
    /// défaut du trait : `World` ne porte pas d'horloge. Une intégration qui
    /// possède `world_time` peut renvoyer
    /// `redstone::sun_angle_from_day_time(world_time)` via un wrapper.
    fn sky_light(&self, pos: Pos) -> u8 {
        use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Z};
        let (x, y, z) = pos;
        let (cx, cz) = (
            x.div_euclid(CHUNK_SIZE_X as i32),
            z.div_euclid(CHUNK_SIZE_Z as i32),
        );
        let (lx, lz) = (
            x.rem_euclid(CHUNK_SIZE_X as i32) as usize,
            z.rem_euclid(CHUNK_SIZE_Z as i32) as usize,
        );
        match self.world.get_chunk(cx, cz) {
            Some(chunk) => match chunk.lock() {
                Ok(chunk) => chunk.sky_light(lx, y.max(0) as usize, lz),
                Err(_) => 15,
            },
            None => 15,
        }
    }

    /// `Level.getSunAngle(1.0F)` = `getTimeOfDay(1.0F) * 2π`, avec l'heure
    /// Vanilla poussée par `App::update_environment`
    /// (`environment::set_time_of_day`). Défaut du thread-local : midi
    /// (`0.0` → angle 0, zénith).
    fn sun_angle(&self) -> f32 {
        crate::world::block::environment::time_of_day() * std::f32::consts::TAU
    }

    /// `Level.updateSkyBrightness` : `(1 − d2 × d0 × d1) × 11` avec
    /// `d2 = 0,5 + 2 × clamp(cos(timeOfDay × 2π), −0,25, 0,25)`,
    /// `d0 = 1 − pluie × 5/16`, `d1` (orage) non exposé (1,0).
    fn sky_darken(&self) -> u8 {
        let rain = if crate::world::block::environment::is_raining() {
            1.0_f64
        } else {
            0.0_f64
        };
        let d0 = 1.0 - rain * 5.0 / 16.0;
        let d1 = 1.0_f64;
        let cos = ((crate::world::block::environment::time_of_day() as f64)
            * std::f64::consts::TAU)
            .cos()
            .clamp(-0.25, 0.25);
        let d2 = 0.5 + 2.0 * cos;
        ((1.0 - d2 * d0 * d1) * 11.0).max(0.0) as u8
    }

    fn dispense(&mut self, pos: Pos) -> bool {
        crate::world::block_entity::dispenser::dispense_from(self.world, pos, &mut self.dirty)
    }

    fn ignite_tnt(&mut self, pos: Pos) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        let block = crate::world::block::block_of_state(state);
        if !crate::world::block_entity::tnt::is_tnt_block(block) {
            return false;
        }
        crate::world::block_entity::tnt::prime_at(
            self.world,
            pos,
            crate::world::block_entity::tnt::TntTrigger::Redstone,
        )
    }

    /// `Level.getEntities(null, area)` pour les déclencheurs de blocs :
    /// entités supplémentaires thread-local
    /// ([`set_extra_trigger_entities`]) + joueur local (AABB Vanilla 0,6 ×
    /// 1,8 : ±0,3 en X/Z, pieds à `y`, 1,8 de haut). Toujours `Some` : le
    /// monde expose les entités (liste éventuellement vide).
    ///
    /// Écart documenté : le joueur vient de `spawner::player_position` (pas de
    /// drapeau spectateur ; l'app ne publie pas le joueur dans la liste).
    fn entity_contacts(&self, area: EntityAabb) -> Option<Vec<EntityContact>> {
        let mut out = Vec::new();
        for contact in self.all_trigger_contacts() {
            if contact.aabb.intersects(&area) {
                out.push(contact);
            }
        }
        Some(out)
    }

    fn all_trigger_contacts(&self) -> Vec<EntityContact> {
        let mut out = Vec::new();
        EXTRA_TRIGGER_ENTITIES.with(|slot| {
            out.extend(slot.borrow().iter().copied());
        });
        if let Some(p) = crate::world::block_entity::spawner::player_position() {
            let player = EntityAabb::new(
                [p[0] - 0.3, p[1], p[2] - 0.3],
                [p[0] + 0.3, p[1] + 1.8, p[2] + 0.3],
            );
            out.push(EntityContact::new(player, true));
        }
        out
    }

    fn minecart_on_rail(&self, pos: Pos) -> bool {
        let rail = EntityAabb::new(
            [pos.0 as f64, pos.1 as f64, pos.2 as f64],
            [pos.0 as f64 + 1.0, pos.1 as f64 + 1.0, pos.2 as f64 + 1.0],
        );
        MINECART_PROBES.with(|slot| {
            slot.borrow().iter().any(|probe| {
                let cart = EntityAabb::new(
                    [
                        probe.aabb_min[0] as f64,
                        probe.aabb_min[1] as f64,
                        probe.aabb_min[2] as f64,
                    ],
                    [
                        probe.aabb_max[0] as f64,
                        probe.aabb_max[1] as f64,
                        probe.aabb_max[2] as f64,
                    ],
                );
                cart.intersects(&rail)
            })
        })
    }

    fn minecart_analog_output(&self, pos: Pos) -> Option<u8> {
        let rail = EntityAabb::new(
            [pos.0 as f64, pos.1 as f64, pos.2 as f64],
            [pos.0 as f64 + 1.0, pos.1 as f64 + 1.0, pos.2 as f64 + 1.0],
        );
        MINECART_PROBES.with(|slot| {
            slot.borrow().iter().find_map(|probe| {
                let cart = EntityAabb::new(
                    [
                        probe.aabb_min[0] as f64,
                        probe.aabb_min[1] as f64,
                        probe.aabb_min[2] as f64,
                    ],
                    [
                        probe.aabb_max[0] as f64,
                        probe.aabb_max[1] as f64,
                        probe.aabb_max[2] as f64,
                    ],
                );
                if cart.intersects(&rail) {
                    probe.analog_output
                } else {
                    None
                }
            })
        })
    }

    fn activate_minecart(&mut self, pos: Pos, kind: super::MinecartKind) -> bool {
        let _ = kind;
        // L'effet (amorçage TNT, désactivation entonnoir) est appliqué par
        // `world::vehicle::Minecart::tick` qui lit `powered` sur le rail ;
        // l'activation redstone indique seulement qu'un wagonnet occupe le rail.
        self.minecart_on_rail(pos)
    }

    /// `TripWireBlock.checkPressed` : le joueur (AABB 0,6 × 1,8) ou une entité
    /// supplémentaire croise l'AABB du fil (0,0625 à 0,15625 pour un fil
    /// attaché ; 0 à 0,5 pour un fil non attaché). Délègue à
    /// [`RedstoneWorld::entity_contacts`] pour rester cohérent avec les
    /// plaques et les entités injectées.
    fn entity_on_tripwire(&self, pos: Pos) -> bool {
        let state = self.world.get_state_world(pos.0, pos.1, pos.2);
        let area = super::tripwire::shape_aabb(pos, state);
        self.entity_contacts(area).is_some_and(|contacts| {
            contacts
                .iter()
                .any(|contact| super::tripwire::contact_triggers(contact, &area))
        })
    }

    /// `StructureBlock.neighborChanged` : met à jour `powered` dans le block
    /// entity et met l'action de `trigger` en file (traitée par l'app avec son
    /// répertoire de monde, un tick plus tard).
    fn structure_block_neighbor_changed(&mut self, pos: Pos, has_signal: bool) {
        // Un bloc de structure posé par worldgen/`/setblock` peut ne pas encore
        // avoir de block entity : en créer un depuis `StructureBlock.MODE`
        // (`StructureBlockEntity` construit par `newBlockEntity`).
        if crate::world::block_entity::get(pos).is_none() {
            let state = self.world.get_state_world(pos.0, pos.1, pos.2);
            let block = crate::world::block::block_of_state(state);
            if crate::world::block_entity::structure::StructureState::is_structure_block(block) {
                let mut structure =
                    crate::world::block_entity::structure::StructureState::default();
                structure.mode = crate::world::block_entity::structure::StructureState::mode_from_state(
                    state,
                );
                crate::world::block_entity::store(
                    pos,
                    crate::world::block_entity::BlockEntity::Structure(structure),
                );
            }
        }
        crate::world::block_entity::structure::redstone_neighbor_changed(pos, has_signal);
    }

    /// `CommandBlock.neighborChanged` : `powered` et file d'exécution du
    /// registre `World.command_blocks`.
    fn command_block_neighbor_changed(&mut self, pos: Pos, powered: bool) {
        self.world.command_blocks.neighbor_changed(pos, powered);
    }

    fn command_block_analog_output(&self, pos: Pos) -> Option<u8> {
        Some(self.world.command_blocks.analog_output(pos))
    }
}

/// Sortie analogique des conteneurs du monde réel
/// (`AbstractContainerMenu.getRedstoneSignalFromContainer`), lue par les
/// comparateurs (`ComparatorBlock.getInputSignal` → `hasAnalogOutputSignal`).
impl<'a> ContainerSignal for WorldRedstone<'a> {
    fn analog_output(&self, pos: Pos) -> Option<u8> {
        crate::world::block_entity::container_signal_at(self.world, pos)
    }
}

/// Glue côté `World` : notifications redstone utilisant la **file du monde**
/// (`World::redstone_ticks`, phase 5 de `World::tick`) et renvoyant les chunks
/// à re-mailler. Le `mem::take` évite l'emprunt double `&mut World` +
/// `&mut world.redstone_ticks`.
impl crate::world::world::World {
    /// `Level.updateNeighbourForOutputSignal(pos, block)` : une entité vient
    /// de changer sa sortie analogique (cadre d'objet, `ItemFrame.setItem` /
    /// `setRotation` / `dropItem`). Pour chaque direction horizontale, si le
    /// voisin direct est un comparateur, il est notifié ; sinon s'il est un
    /// conducteur de redstone (`isSolidBlock`), le bloc d'après l'est à son
    /// tour. Renvoie les chunks à re-mailler.
    pub fn redstone_output_signal_changed(&mut self, pos: Pos) -> Vec<(i32, i32)> {
        if !super::ready() {
            return Vec::new();
        }
        use super::Dir;
        let mut comparators: Vec<Pos> = Vec::new();
        for dir in [Dir::North, Dir::South, Dir::West, Dir::East] {
            let n = super::dir::offset(pos, dir);
            let state = self.get_state_world(n.0, n.1, n.2);
            let block = crate::world::block::block_of_state(state);
            let name = crate::minecraft_data::block_name(block);
            if name == "comparator" {
                comparators.push(n);
                continue;
            }
            if !super::registry::default_is_solid(state, block) {
                continue;
            }
            let beyond = super::dir::offset(n, dir);
            let bstate = self.get_state_world(beyond.0, beyond.1, beyond.2);
            let bblock = crate::world::block::block_of_state(bstate);
            if crate::minecraft_data::block_name(bblock) == "comparator" {
                comparators.push(beyond);
            }
        }
        comparators.sort_unstable();
        comparators.dedup();
        if comparators.is_empty() {
            return Vec::new();
        }
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        for cpos in comparators {
            super::neighbor_changed(&mut adapter, &mut ticks, cpos, pos);
        }
        let mut dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        dirty.sort_unstable();
        dirty.dedup();
        dirty
    }

    /// Un état a changé à `pos` (`Block.updateNeighbourShapes`) : recalcule la
    /// poudre autour, torches, portes logiques, lampes, pistons, observateurs.
    pub fn redstone_neighbor_changed(&mut self, pos: Pos) -> Vec<(i32, i32)> {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        super::on_neighbor_changed(&mut adapter, &mut ticks, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        dirty
    }

    /// Bascule un levier (`true` si c'était bien un levier) et renvoie les
    /// chunks à re-mailler.
    pub fn redstone_toggle_lever(&mut self, pos: Pos) -> (bool, Vec<(i32, i32)>) {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let toggled = super::toggle_lever(&mut adapter, &mut ticks, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        (toggled, dirty)
    }

    /// Presse un bouton (`false` s'il est déjà pressé) et planifie sa relâche.
    pub fn redstone_press_button(&mut self, pos: Pos) -> (bool, Vec<(i32, i32)>) {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let pressed = super::press_button(&mut adapter, &mut ticks, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        (pressed, dirty)
    }

    /// Presse/relâche une plaque de pression (`true` si c'était une plaque).
    pub fn redstone_set_pressure_plate(
        &mut self,
        pos: Pos,
        pressed: bool,
    ) -> (bool, Vec<(i32, i32)>) {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let ok = super::set_pressure_plate(&mut adapter, &mut ticks, pos, pressed);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        (ok, dirty)
    }

    /// Clic droit sur un bloc de note (`NoteBlock.use`) : cycle de la note,
    /// instrument recalculé, lecture mise en file (`pending_note_blocks`).
    pub fn redstone_note_block_use(
        &mut self,
        pos: Pos,
        cycle: bool,
    ) -> Option<(Vec<(i32, i32)>, u8, &'static str)> {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let result = super::note_block_use(&mut adapter, &mut ticks, pos, cycle);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        result.map(|(note, instrument)| (dirty, note, instrument))
    }

    /// Fait sonner une cloche à la main (`BellBlock.onHit` → `attemptToRing`) :
    /// met le son en file (`pending_bells`). Renvoie `false` si ce n'est pas
    /// une cloche.
    pub fn redstone_bell_ring(&mut self, pos: Pos) -> (bool, Vec<(i32, i32)>) {
        let mut adapter = WorldRedstone::new(self);
        let ok = super::bell_ring(&mut adapter, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        (ok, dirty)
    }

    /// Clic droit sur un répéteur (`RepeaterBlock.use`) : cycle du délai.
    pub fn redstone_use_repeater(&mut self, pos: Pos) -> Option<Vec<(i32, i32)>> {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let ok = super::repeater_use(&mut adapter, &mut ticks, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        if ok { Some(dirty) } else { None }
    }

    /// Clic droit sur un comparateur (`ComparatorBlock.use`) : cycle du mode
    /// et rafraîchissement de la sortie. Renvoie `(chunks modifiés, subtract)`.
    pub fn redstone_use_comparator(
        &mut self,
        pos: Pos,
    ) -> Option<(Vec<(i32, i32)>, bool)> {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let result = super::comparator_use(&mut adapter, &mut ticks, pos);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        result.map(|subtract| (dirty, subtract))
    }

    /// `DetectorRailBlock`/`ActivatorRailBlock.onMinecartPass` pour un
    /// wagonnet de l'app à `pos` : met à jour le rail détecteur (`powered`,
    /// sortie analogique lue via les sondes) ou appelle
    /// [`RedstoneWorld::activate_minecart`]. Renvoie les chunks à re-mailler.
    pub fn redstone_minecart_pass(
        &mut self,
        pos: Pos,
        kind: crate::redstone::MinecartKind,
    ) -> (bool, Vec<(i32, i32)>) {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let ok = crate::redstone::on_minecart_pass(&mut adapter, &mut ticks, pos, kind);
        let dirty = std::mem::take(&mut adapter.dirty);
        drop(adapter);
        self.redstone_ticks = ticks;
        (ok, dirty)
    }

    /// Clic droit sur un détecteur de lumière du jour
    /// (`DaylightDetectorBlock.use`) : bascule `inverted` et recalcule
    /// immédiatement `power`. Renvoie `false` si `pos` n'en est pas un.
    pub fn redstone_cycle_daylight(&mut self, pos: Pos) -> bool {
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let mut adapter = WorldRedstone::new(self);
        let ok = super::cycle_inverted(&mut adapter, &mut ticks, pos);
        drop(adapter);
        self.redstone_ticks = ticks;
        ok
    }

    /// `NoteBlock.setInstrument` : recalcule l'instrument d'un bloc de note
    /// selon les blocs au-dessus/en dessous (placement posé par le joueur).
    pub fn update_note_block_instrument(&mut self, pos: Pos) -> Vec<(i32, i32)> {
        if !super::ready() {
            return Vec::new();
        }
        let mut adapter = WorldRedstone::new(self);
        let state = adapter.get_state(pos);
        if super::registry::kind(adapter.block_id(state)) == super::registry::Kind::NoteBlock {
            let instrument = super::note::instrument_at(&adapter, pos);
            if super::props::prop(state, "instrument") != Some(instrument) {
                if let Some(next) = super::props::with_str(state, "instrument", instrument) {
                    adapter.set_state(pos, next);
                }
            }
        }
        std::mem::take(&mut adapter.dirty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemStack;
    use crate::world::block_entity::{self, BlockEntity, ChestState, HopperState};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
    }

    /// Monde à un chunk vide (pas de worldgen : tests rapides et déterministes).
    /// Les positions du test (2000..) vivent dans le chunk (125, 125).
    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((125, 125), Arc::new(Mutex::new(Chunk::new(125, 125))));
        world
    }

    /// `WorldRedstone` expose la sortie analogique **réelle** des conteneurs
    /// (`container_signal`) : le comparateur du monde lit un coffre/hopper du
    /// registre — fin de l'écart d'audit « comparateurs inertes ».
    #[test]
    fn world_redstone_exposes_container_signals() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(1);
        let chest = (2000, 64, 2000);
        let hopper = (2001, 64, 2000);
        let stone = crate::world::chunk::BLOCK_STONE;
        world.set_block_world(
            chest.0,
            chest.1,
            chest.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        world.set_block_world(
            hopper.0,
            hopper.1,
            hopper.2,
            crate::minecraft_data::id_by_name("hopper").unwrap(),
        );

        // Conteneurs vides (états jamais créés) : signal 0.
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(ContainerSignal::analog_output(&adapter, chest), Some(0));
            assert_eq!(ContainerSignal::analog_output(&adapter, hopper), Some(0));
            assert!(
                adapter.container_signal().is_some(),
                "l'adaptateur fournit ContainerSignal"
            );
        }

        // Coffre : 1 pile pleine sur 27 → floor(14/27) + 1 = 1.
        let mut c = ChestState::single();
        c.slots[0] = ItemStack::new(stone, 64);
        block_entity::store(chest, BlockEntity::Chest(c));
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(ContainerSignal::analog_output(&adapter, chest), Some(1));
        }

        // Hopper plein (5 × 64) → 15.
        let mut h = HopperState::default();
        for s in h.slots.iter_mut() {
            *s = ItemStack::new(stone, 64);
        }
        block_entity::store(hopper, BlockEntity::Hopper(h));
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(
                ContainerSignal::analog_output(&adapter, hopper),
                Some(15),
                "hopper plein"
            );
        }

        // Bloc non conteneur : aucune sortie (`hasAnalogOutputSignal` faux).
        let stone_pos = (2002, 64, 2000);
        world.set_block_world(stone_pos.0, stone_pos.1, stone_pos.2, stone);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(ContainerSignal::analog_output(&adapter, stone_pos), None);
        }

        block_entity::forget(chest);
        block_entity::forget(hopper);
    }

    /// `NoteBlock.getCustomSoundId` : instrument `custom_head` (tête de
    /// joueur au-dessus) lit `note_block_sound` sur `SkullBlockEntity` et émet
    /// un son personnalisé ; sans champ ou sans tête, silence (`triggerEvent`
    /// renvoie faux). Les instruments normaux restent dans `pending_note_blocks`.
    #[test]
    fn note_block_custom_head_lit_note_block_sound_de_la_tete() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut world = empty_world(2);
        let pos = (2003, 64, 2000);
        let skull_pos = (pos.0, pos.1 + 1, pos.2);
        {
            let mut adapter = WorldRedstone::new(&mut world);
            adapter.world.vibration_log.clear();
            RedstoneWorld::note_block_play(&mut adapter, pos, "custom_head", 0);
            assert!(
                adapter.world.take_note_block_custom_events().is_empty(),
                "sans tête au-dessus : silence"
            );
            assert!(
                adapter
                    .world
                    .vibration_log
                    .iter()
                    .any(|(_, e, _)| *e == crate::world::game_event::GameEvent::NoteBlockPlay),
                "NOTE_BLOCK_PLAY émis même quand le son personnalisé échoue"
            );
        }
        block_entity::store(
            skull_pos,
            BlockEntity::Skull(crate::world::block_entity::SkullState {
                note_block_sound: Some("minecraft:block.note_block.harp".into()),
                ..Default::default()
            }),
        );
        {
            let mut adapter = WorldRedstone::new(&mut world);
            adapter.world.vibration_log.clear();
            RedstoneWorld::note_block_play(&mut adapter, pos, "custom_head", 0);
            assert_eq!(
                adapter.world.take_note_block_custom_events(),
                vec![(pos, "minecraft:block.note_block.harp".to_string())]
            );
            assert!(
                adapter.world.take_note_block_events().is_empty(),
                "pas de note normale pour un custom_head"
            );
            assert!(
                adapter.world.vibration_log.iter().any(|(_, event, src)| {
                    *event == crate::world::game_event::GameEvent::NoteBlockPlay
                        && *src == [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]
                }),
                "NOTE_BLOCK_PLAY émis même pour un custom_head"
            );
        }
        {
            let mut adapter = WorldRedstone::new(&mut world);
            RedstoneWorld::note_block_play(&mut adapter, pos, "harp", 5);
            assert_eq!(
                adapter.world.take_note_block_events(),
                vec![(pos, "harp", 5)]
            );
        }
        block_entity::clear_registry();
    }

    /// `WorldRedstone::entity_contacts` expose les entités supplémentaires
    /// thread-local et le joueur (`spawner::player_position`, AABB 0,6 × 1,8) ;
    /// `entity_on_tripwire` s'appuie sur la même requête.
    #[test]
    fn entity_contacts_expose_joueur_et_entites_supplementaires() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(3);
        let area = EntityAabb::new([2000.0, 64.0, 2000.0], [2001.0, 65.0, 2001.0]);
        let contact = EntityContact::new(
            EntityAabb::new([2000.2, 64.0, 2000.2], [2000.5, 64.25, 2000.5]),
            false,
        );
        set_extra_trigger_entities(vec![contact]);
        crate::world::block_entity::spawner::set_player_position(Some([2000.5, 64.0, 2000.5]));
        {
            let adapter = WorldRedstone::new(&mut world);
            let list = adapter
                .entity_contacts(area)
                .expect("le monde réel expose les entités");
            assert!(list.contains(&contact), "entité supplémentaire");
            assert!(
                list.iter().any(|c| c.living
                    && c.aabb.min[0] < 2000.8
                    && c.aabb.max[0] > 2000.2),
                "joueur ajouté avec son AABB 0,6 × 1,8"
            );
            let far = EntityAabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
            assert!(adapter.entity_contacts(far).unwrap().is_empty());
            assert!(
                adapter.entity_on_tripwire((2000, 64, 2000)),
                "le joueur intersecte l'AABB d'un fil non attaché"
            );
        }
        crate::world::block_entity::spawner::set_player_position(None);
        clear_extra_trigger_entities();
    }

    /// Rails détecteurs/activateurs du monde réel : les sondes de wagonnets
    /// (`set_minecart_probes`) alimentent `minecart_on_rail` et la sortie
    /// analogique ; `redstone_minecart_pass` met `powered=true`, puis le tick
    /// planifié (20 ticks) relâche quand le wagonnet n'est plus là.
    #[test]
    fn rails_detecteurs_et_wagonnets_du_monde_reel() {
        data();
        let _guard = block_entity::test_lock();
        let clear = || {
            set_extra_trigger_entities(Vec::new());
            clear_minecart_probes();
        };
        let mut world = empty_world(4);
        let rail_pos = (2000, 64, 2000);
        let stone_id = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_state_world(
            rail_pos.0,
            rail_pos.1 - 1,
            rail_pos.2,
            crate::world::block::default_state(stone_id),
        );
        let rail_id = crate::minecraft_data::id_by_name("detector_rail").unwrap();
        let rail_state = crate::world::block::default_state(rail_id);
        world.set_state_world(rail_pos.0, rail_pos.1, rail_pos.2, rail_state);
        assert_eq!(
            crate::world::block::property(rail_state, "powered"),
            Some("false")
        );

        // Wagonnet au-dessus du rail : présent + sortie analogique de coffre.
        set_minecart_probes(vec![MinecartProbe::new(
            [2000.5, 64.0, 2000.5],
            crate::redstone::MinecartKind::Normal,
            Some(7),
        )]);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert!(adapter.minecart_on_rail(rail_pos));
            assert_eq!(adapter.minecart_analog_output(rail_pos), Some(7));
            assert!(!adapter.minecart_on_rail((2002, 64, 2000)));
        }
        let (changed, _dirty) =
            world.redstone_minecart_pass(rail_pos, crate::redstone::MinecartKind::Normal);
        assert!(changed, "rail détecteur bascule");
        let powered = world.get_state_world(rail_pos.0, rail_pos.1, rail_pos.2);
        assert_eq!(
            crate::world::block::property(powered, "powered"),
            Some("true")
        );

        // Wagonnet retiré : la re-vérification planifiée (20 ticks) relâche
        // le rail (le tick de monde draine la file redstone).
        clear();
        for _ in 0..21 {
            world.tick();
        }
        let released = world.get_state_world(rail_pos.0, rail_pos.1, rail_pos.2);
        assert_eq!(
            crate::world::block::property(released, "powered"),
            Some("false")
        );
        clear();
    }

    /// Détecteur de lumière du jour : clic droit (`cycle_inverted`) et
    /// formule `getSunAngle`/`getSkyDarken` depuis l'heure Vanilla poussée
    /// par `environment::set_time_of_day`.
    #[test]
    fn detecteur_lumiere_clic_et_angle_solaire_reel() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(5);
        let pos = (2004, 64, 2000);
        let id = crate::minecraft_data::id_by_name("daylight_detector").unwrap();
        let state = crate::world::block::default_state(id);
        world.set_state_world(pos.0, pos.1, pos.2, state);

        // Midi (0,0) : angle 0, ciel clair non assombri.
        crate::world::block::environment::set_time_of_day(0.0);
        crate::world::block::environment::set_raining(false);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert!(adapter.sun_angle().abs() < 1e-6);
            assert_eq!(adapter.sky_darken(), 0);
        }
        // Pluie à midi : assombrissement Vanilla ≈ 3.
        crate::world::block::environment::set_raining(true);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(adapter.sky_darken(), 3);
        }
        crate::world::block::environment::set_raining(false);
        // Minuit (0,5) : angle π, skyDarken 11.
        crate::world::block::environment::set_time_of_day(0.5);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert!((adapter.sun_angle() - std::f32::consts::PI).abs() < 1e-5);
            assert_eq!(adapter.sky_darken(), 11);
        }

        // Clic droit sur le détecteur : bascule `inverted` + recalcul.
        crate::world::block::environment::set_time_of_day(0.0);
        assert!(world.redstone_cycle_daylight(pos));
        let toggled = world.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(
            crate::world::block::property(toggled, "inverted"),
            Some("true")
        );
        // Non détecteur : refus.
        let stone_pos = (2005, 64, 2000);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_state_world(stone_pos.0, stone_pos.1, stone_pos.2, crate::world::block::default_state(stone));
        assert!(!world.redstone_cycle_daylight(stone_pos));
        // Remise à l'état par défaut pour les autres tests du thread.
        crate::world::block::environment::set_time_of_day(0.0);
        crate::world::block::environment::set_raining(false);
    }

    /// Piston : l'adaptateur expose les bornes de construction (`0..height-1`)
    /// et `piston_drop_block` met le bloc `DESTROY` en file de butin du monde.
    #[test]
    fn piston_bornes_et_butin_dans_le_monde_reel() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(6);
        let torch_state =
            crate::world::block::default_state(crate::minecraft_data::id_by_name("redstone_torch").unwrap());
        let (pos, state) = {
            let mut adapter = WorldRedstone::new(&mut world);
            assert_eq!(adapter.min_build_y(), 0);
            assert_eq!(adapter.max_build_y(), adapter.world.dimension.height() - 1);
            adapter.piston_drop_block((2000, 65, 2000), torch_state);
            adapter.piston_sound((2000, 65, 2000), true);
            adapter.piston_sound((2001, 65, 2000), false);
            ((2000, 65, 2000), torch_state)
        };
        let drops = world.take_piston_drops();
        assert_eq!(drops, vec![(pos, state)]);
        assert!(world.take_piston_drops().is_empty());
        assert_eq!(
            world.take_piston_events(),
            vec![(pos, true), ((2001, 65, 2000), false)]
        );
        assert!(world.take_piston_events().is_empty());
    }
    /// `ComparatorBlock.getItemFrame` : l'adaptateur expose les cadres d'objet
    /// publiés par l'app (un seul cadre de la direction demandée dans la
    /// cellule), et `redstone_output_signal_changed` notifie le comparateur
    /// adjacent ou derrière un bloc conducteur.
    #[test]
    fn cadres_objet_exposes_au_comparateur() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(8);
        let name_id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap();
        let stone = crate::world::block::default_state(name_id("stone"));
        let comparator = crate::world::block::state_with_over(
            crate::world::block::default_state(name_id("comparator")),
            &[("facing", "east")],
        )
        .unwrap();
        let comp_pos = (2000, 64, 2000);
        world.set_state_world(2000, 63, 2000, stone);
        world.set_state_world(2001, 64, 2000, stone);
        world.set_state_world(comp_pos.0, comp_pos.1, comp_pos.2, comparator);
        let frame_pos = (2002, 64, 2000);
        set_item_frame_probes(vec![ItemFrameProbe {
            pos: frame_pos,
            dir: super::super::Dir::East,
            output: 5,
        }]);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(
                adapter.item_frame_analog_output(frame_pos, super::super::Dir::East),
                Some(5)
            );
            assert_eq!(
                adapter.item_frame_analog_output(frame_pos, super::super::Dir::West),
                None
            );
        }
        // Le comparateur derrière la pierre est notifié (tick planifié).
        let _ = world.redstone_output_signal_changed(frame_pos);
        assert!(
            world.redstone_ticks.is_scheduled(comp_pos),
            "tick du comparateur planifié derrière le bloc conducteur"
        );
        // Deux cadres dans la même cellule + même direction : `list.size() != 1`
        // → le comparateur ne voit aucun cadre (`getItemFrame` renvoie null).
        set_item_frame_probes(vec![
            ItemFrameProbe {
                pos: frame_pos,
                dir: super::super::Dir::East,
                output: 5,
            },
            ItemFrameProbe {
                pos: frame_pos,
                dir: super::super::Dir::East,
                output: 2,
            },
        ]);
        {
            let adapter = WorldRedstone::new(&mut world);
            assert_eq!(
                adapter.item_frame_analog_output(frame_pos, super::super::Dir::East),
                None
            );
        }
        clear_item_frame_probes();
    }

    /// **Mesure reproductible** (`#[ignore]`) : micro-bench des accesseurs de
    /// propriétés redstone (`with_u8`/`prop_u8`, 200 000 appels) et puissance
    /// reçue par une poudre (`power::received_power`, 20 000 appels) sur un
    /// monde réel avec torche, poudre et blocs conducteurs.
    /// `cargo test --bin minecraft_rs --profile test bench_redstone_props_et_power -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_redstone_props_et_power() {
        use std::time::Instant;
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(99);
        let name_id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap();
        let stone = crate::world::block::default_state(name_id("stone"));
        let wire_state = crate::world::block::state_with_over(
            crate::world::block::default_state(name_id("redstone_wire")),
            &[("power", "7")],
        )
        .unwrap();
        let torch = crate::world::block::default_state(name_id("redstone_torch"));
        for dx in -2..=2 {
            for dz in -2..=2 {
                world.set_state_world(2000 + dx, 63, 2000 + dz, stone);
            }
        }
        world.set_state_world(2000, 64, 2000, torch);
        world.set_state_world(2001, 64, 2000, wire_state);

        let rounds = 5usize;
        let mut best_props = f64::INFINITY;
        for _ in 0..rounds {
            let t = Instant::now();
            let mut acc = 0u32;
            for i in 0..200_000u32 {
                let s = super::super::props::with_u8(wire_state, "power", (i % 16) as u8)
                    .unwrap_or(wire_state);
                acc += u32::from(
                    super::super::props::prop_u8(s, "power").unwrap_or(0),
                );
            }
            std::hint::black_box(acc);
            best_props = best_props.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let pos = (2001, 64, 2000);
        let emitted = {
            let adapter = WorldRedstone::new(&mut world);
            super::super::power::received_power(&adapter, pos, true)
        };
        let mut best_power = f64::INFINITY;
        for _ in 0..rounds {
            let adapter = WorldRedstone::new(&mut world);
            let t = Instant::now();
            let mut acc = 0u32;
            for _ in 0..20_000 {
                acc += u32::from(super::super::power::received_power(&adapter, pos, true));
            }
            std::hint::black_box(acc);
            best_power = best_power.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert!(emitted > 0);
        println!(
            "bench_redstone_props_et_power : props 200k = {best_props:.2} ms ; received_power 20k = {best_power:.2} ms (power={emitted})"
        );
    }

    /// `canSurvive` branché sur les formes réelles du monde : une torche posée
    /// sur de la pierre OU sur une barrière (support CENTER) survit, tombe avec
    /// son butin quand son support disparaît ; une poudre au-dessus d'un hopper
    /// survit (`canSurviveOn`).
    #[test]
    fn support_des_composants_sur_formes_reelles() {
        data();
        let _guard = block_entity::test_lock();
        let mut world = empty_world(7);
        let name_id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap();
        let air = crate::world::block::default_state(name_id("air"));
        let stone = crate::world::block::default_state(name_id("stone"));
        let fence = crate::world::block::default_state(name_id("oak_fence"));
        let torch_state = crate::world::block::default_state(name_id("redstone_torch"));
        let wire_state = crate::world::block::default_state(name_id("redstone_wire"));
        let hopper_state = crate::world::block::default_state(name_id("hopper"));

        // Torche sur pierre : support CENTER présent.
        let torch = (2000, 64, 2000);
        world.set_state_world(2000, 63, 2000, stone);
        world.set_state_world(torch.0, torch.1, torch.2, torch_state);
        world.redstone_neighbor_changed(torch);
        assert_eq!(world.get_block_world(torch.0, torch.1, torch.2), name_id("redstone_torch"));
        // Retrait de la pierre : la torche tombe et dépose son butin.
        world.set_state_world(2000, 63, 2000, air);
        world.redstone_neighbor_changed((2000, 63, 2000));
        assert_eq!(world.get_block_world(torch.0, torch.1, torch.2), name_id("air"));
        assert!(world.take_piston_drops().contains(&(torch, torch_state)));

        // Torche sur une barrière (boîte centrale) : `SupportType.CENTER` OK.
        let torch2 = (2002, 64, 2000);
        world.set_state_world(2002, 63, 2000, fence);
        world.set_state_world(torch2.0, torch2.1, torch2.2, torch_state);
        world.redstone_neighbor_changed(torch2);
        assert_eq!(world.get_block_world(torch2.0, torch2.1, torch2.2), name_id("redstone_torch"));

        // Poudre au-dessus d'un hopper : acceptée même sans face rigide.
        let wire = (2004, 64, 2000);
        world.set_state_world(2004, 63, 2000, hopper_state);
        world.set_state_world(wire.0, wire.1, wire.2, wire_state);
        world.redstone_neighbor_changed(wire);
        assert_eq!(world.get_block_world(wire.0, wire.1, wire.2), name_id("redstone_wire"));
        // Hopper retiré : la poudre tombe avec son butin.
        world.set_state_world(2004, 63, 2000, air);
        world.redstone_neighbor_changed((2004, 63, 2000));
        assert_eq!(world.get_block_world(wire.0, wire.1, wire.2), name_id("air"));
        assert!(
            world.take_piston_drops().iter().any(|(p, s)| {
                *p == wire
                    && crate::world::block::block_of_state(*s)
                        == name_id("redstone_wire")
            }),
            "butin de la poudre de redstone"
        );
    }

}
