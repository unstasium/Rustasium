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
//   · `entity_contacts` → joueur (`block_entity::spawner::player_position`,
//     AABB 0,6 × 1,8) + entités supplémentaires thread-local
//     ([`set_extra_trigger_entities`], pour mobs/items/armures/projectiles
//     injectés par l'appelant) : plaques de pression et fil de déclenchement.
//     L'app ne remplit pas encore la liste supplémentaire (écart de câblage
//     hors périmètre de ce module).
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
    /// items, armures, projectiles…). Le joueur est ajouté séparément depuis
    /// `spawner::player_position` : ne pas le dupliquer ici.
    static EXTRA_TRIGGER_ENTITIES: RefCell<Vec<EntityContact>> = RefCell::new(Vec::new());
}

/// Remplace la liste thread-local des entités supplémentaires exposées aux
/// plaques de pression et au fil de déclenchement (`RedstoneWorld::
/// entity_contacts`). L'app appelante peut y publier un instantané des mobs,
/// items, armures et projectiles de la dimension courante avant le tick
/// redstone (câblage app hors périmètre de ce module ; le joueur vient déjà de
/// `spawner::player_position`).
pub fn set_extra_trigger_entities(entities: Vec<EntityContact>) {
    EXTRA_TRIGGER_ENTITIES.with(|slot| *slot.borrow_mut() = entities);
}

/// Vide la liste thread-local des entités supplémentaires.
pub fn clear_extra_trigger_entities() {
    EXTRA_TRIGGER_ENTITIES.with(|slot| slot.borrow_mut().clear());
}

impl<'a> RedstoneWorld for WorldRedstone<'a> {
    fn get_state(&self, pos: Pos) -> u16 {
        self.world.get_state_world(pos.0, pos.1, pos.2)
    }

    fn note_block_play(&mut self, pos: Pos, instrument: &'static str, note: u8) {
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

    /// Le moteur ne porte pas d'horloge dans `World` : on s'appuie sur le
    /// thread-local jour/nuit déjà utilisé par `world::block::environment`
    /// (`set_daytime`). Jour → zénith (angle 0), nuit → angle PI.
    fn sun_angle(&self) -> f32 {
        if crate::world::block::environment::daytime() {
            0.0
        } else {
            std::f32::consts::PI
        }
    }

    /// Pluie : assombrissement approché de Vanilla (`getSkyDarken` ≈ 3 pour
    /// une pluie claire, 0 par beau temps). L'orage n'est pas exposé.
    fn sky_darken(&self) -> u8 {
        if crate::world::block::environment::is_raining() {
            3
        } else {
            0
        }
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
    /// drapeau spectateur) ; les mobs/items/armures/projectiles de l'app ne
    /// sont pas encore publiés dans la liste supplémentaire (câblage app hors
    /// périmètre).
    fn entity_contacts(&self, area: EntityAabb) -> Option<Vec<EntityContact>> {
        let mut out = Vec::new();
        EXTRA_TRIGGER_ENTITIES.with(|slot| {
            for contact in slot.borrow().iter() {
                if contact.aabb.intersects(&area) {
                    out.push(*contact);
                }
            }
        });
        if let Some(p) = crate::world::block_entity::spawner::player_position() {
            let player = EntityAabb::new(
                [p[0] - 0.3, p[1], p[2] - 0.3],
                [p[0] + 0.3, p[1] + 1.8, p[2] + 0.3],
            );
            if player.intersects(&area) {
                out.push(EntityContact::new(player, true));
            }
        }
        Some(out)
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
            RedstoneWorld::note_block_play(&mut adapter, pos, "custom_head", 0);
            assert!(
                adapter.world.take_note_block_custom_events().is_empty(),
                "sans tête au-dessus : silence"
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
            RedstoneWorld::note_block_play(&mut adapter, pos, "custom_head", 0);
            assert_eq!(
                adapter.world.take_note_block_custom_events(),
                vec![(pos, "minecraft:block.note_block.harp".to_string())]
            );
            assert!(
                adapter.world.take_note_block_events().is_empty(),
                "pas de note normale pour un custom_head"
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
}
