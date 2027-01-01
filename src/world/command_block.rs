// world/command_block.rs - Système d'exécution des blocs de commande (Vanilla)
//
// Trois types de blocs :
//   - CommandBlock (impulse) : s'active une fois quand il reçoit un signal redstone
//   - ChainCommandBlock : s'active quand un bloc de commande précédent dans la chaîne s'active
//   - RepeatingCommandBlock : s'active à chaque tick (20 Hz)
//
// Le registre **collecte** les commandes à exécuter : le monde tourne sous
// `Arc<Mutex<World>>` et les commandes ont besoin de `&mut App` (dispatcher
// Brigadier). `World::tick` remplit `World::pending_commands`, et
// l'application les exécute hors du verrou puis renvoie le résultat à
// [`World::report_command_result`] (propagation des chaînes conditionnelles).
//
// Intégration 1.20.1 :
//   · pose : `data_for_state` crée l'état depuis le bloc (`mode`, `facing`,
//     `conditional`, `auto` = vrai pour le bloc chaîne) et le nom personnalisé
//     de l'item ; casse : entrée retirée du registre ;
//   · redstone : `neighbor_changed` met à jour `powered` et arme les blocs
//     impulse sur front montant (`conditionMet` = bloc derrière avec
//     `successCount > 0` pour un bloc conditionnel) ; les blocs repeating
//     s'exécutent tant qu'ils sont `powered` ou Always Active ;
//   · sortie analogique : `analog_output` = `successCount` 0-15 (comparateur) ;
//   · persistance native (`block_entities.json`, kinds `command_block` /
//     `chain_command_block` / `repeating_command_block`) et Anvil/Java
//     (`CommandBlockEntity.saveAdditional` + `BaseCommandBlock.save`, champs
//     inconnus préservés) ;
//   · `begin_command` remet `successCount` à 0 avant chaque exécution ;
//   · `World::tick_command_blocks` resynchronise le registre sur l'état des
//     blocs chargés (`facing`/`conditional`, nouvelle variante, retrait).
//
// Écran d'édition (`src/ui/screens/command_block.rs`, portage de
// `AbstractCommandBlockEditScreen` + `CommandBlockEditScreen`) : l'état édité
// (`CommandBlockEdit`) est relu par [`CommandBlockRegistry::edit_snapshot`] et
// appliqué par [`CommandBlockRegistry::apply_edit`] + [`edit_world_state`]
// (mêmes effets que `ServerGamePacketListenerImpl.handleSetCommandBlock` :
// `setCommand`, `setTrackOutput` + effacement de `LastOutput` si décoché,
// `setAutomatic`, changement de variante de bloc si le mode change).
//
// Écarts documentés :
//   · l'ouverture de l'écran par clic droit (`CommandBlock.use` →
//     `openCommandBlock`) est câblée dans `app/gameplay.rs::use_block` pour
//     les joueurs créatifs/op (`canUseGameMasterBlocks`) ;
//   · le paquet de retour `advMode.setCommand.success` (« Command set: %s »)
//     n'est pas émis côté chat : le retour de commande du bloc reste porté par
//     `last_output`/`LastOutput` ;
//   · l'exécution d'un bloc impulse armé par la redstone part à la phase des
//     blocs de commande du même tick de monde (Vanilla : tick planifié à 1).

use crate::world::tick::Pos;
use mc_anvil::nbt::Tag;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// Directions Vanilla (`Direction` : ordre des identifiants NBT `facing`).
pub const DIRECTION_DOWN: u8 = 0;
pub const DIRECTION_UP: u8 = 1;
pub const DIRECTION_NORTH: u8 = 2;
pub const DIRECTION_SOUTH: u8 = 3;
pub const DIRECTION_WEST: u8 = 4;
pub const DIRECTION_EAST: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandBlockMode {
    Impulse,
    Chain,
    Repeating,
}

impl CommandBlockMode {
    /// Identifiant NBT Vanilla (`CommandBlock.Mode`).
    pub fn nbt_name(self) -> &'static str {
        match self {
            CommandBlockMode::Impulse => "impulse",
            CommandBlockMode::Chain => "chain",
            CommandBlockMode::Repeating => "repeating",
        }
    }

    /// Nom du bloc dans le monde (`CommandBlock` / `ChainCommandBlock` /
    /// `RepeatingCommandBlock`).
    pub fn block_name(self) -> &'static str {
        match self {
            CommandBlockMode::Impulse => "command_block",
            CommandBlockMode::Chain => "chain_command_block",
            CommandBlockMode::Repeating => "repeating_command_block",
        }
    }

    /// Identifiant Java du block entity (`minecraft:command_block`, …).
    pub fn java_id(self) -> &'static str {
        match self {
            CommandBlockMode::Impulse => "minecraft:command_block",
            CommandBlockMode::Chain => "minecraft:chain_command_block",
            CommandBlockMode::Repeating => "minecraft:repeating_command_block",
        }
    }

    /// Lecture du champ NBT `Mode` (repli `impulse` Vanilla).
    pub fn from_nbt_name(name: &str) -> Option<Self> {
        match name {
            "impulse" => Some(CommandBlockMode::Impulse),
            "chain" => Some(CommandBlockMode::Chain),
            "repeating" => Some(CommandBlockMode::Repeating),
            _ => None,
        }
    }
}

/// Décalage d'une position dans une direction Vanilla.
fn direction_offset(direction: u8) -> Pos {
    match direction {
        DIRECTION_DOWN => (0, -1, 0),
        DIRECTION_UP => (0, 1, 0),
        DIRECTION_NORTH => (0, 0, -1),
        DIRECTION_SOUTH => (0, 0, 1),
        DIRECTION_WEST => (-1, 0, 0),
        DIRECTION_EAST => (1, 0, 0),
        // Direction inconnue : aucune propagation (pas de panique).
        _ => (0, 0, 0),
    }
}

fn offset_pos(pos: Pos, offset: Pos) -> Pos {
    (pos.0 + offset.0, pos.1 + offset.1, pos.2 + offset.2)
}

/// `Direction` Vanilla depuis la propriété de bloc `facing` (défaut north,
/// comme `CommandBlock.DEFAULT_FACING`).
pub fn facing_from_property(name: &str) -> u8 {
    match name {
        "down" => DIRECTION_DOWN,
        "up" => DIRECTION_UP,
        "south" => DIRECTION_SOUTH,
        "west" => DIRECTION_WEST,
        "east" => DIRECTION_EAST,
        _ => DIRECTION_NORTH,
    }
}

/// Nom de propriété `facing` pour une direction Vanilla.
pub fn facing_name(facing: u8) -> &'static str {
    match facing {
        DIRECTION_DOWN => "down",
        DIRECTION_UP => "up",
        DIRECTION_NORTH => "north",
        DIRECTION_SOUTH => "south",
        DIRECTION_WEST => "west",
        DIRECTION_EAST => "east",
        _ => "north",
    }
}

/// `CommandBlockMode` depuis le nom du bloc.
pub fn mode_for_block_name(name: &str) -> Option<CommandBlockMode> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    match name {
        "command_block" => Some(CommandBlockMode::Impulse),
        "chain_command_block" => Some(CommandBlockMode::Chain),
        "repeating_command_block" => Some(CommandBlockMode::Repeating),
        _ => None,
    }
}

/// `CommandBlockMode` depuis l'identifiant Java du block entity.
pub fn mode_for_java_id(id: &str) -> Option<CommandBlockMode> {
    mode_for_block_name(id)
}

/// Vrai pour les trois blocs de commande.
pub fn is_command_block_block(block_id: u16) -> bool {
    mode_for_block_name(crate::minecraft_data::block_name(block_id)).is_some()
}

/// `CommandBlock.newBlockEntity` + état de pose (`facing`, `conditional`,
/// `auto` = `this.automatic` : vrai pour le bloc chaîne uniquement).
pub fn data_for_state(state: u16) -> Option<CommandBlockData> {
    let block = crate::world::block::block_of_state(state);
    let mode = mode_for_block_name(crate::minecraft_data::block_name(block))?;
    let facing = facing_from_property(
        crate::world::block::property(state, "facing").unwrap_or("north"),
    );
    let conditional =
        crate::world::block::property(state, "conditional") == Some("true");
    Some(CommandBlockData {
        mode,
        facing,
        conditional,
        // `Blocks.REPEATING_COMMAND_BLOCK` / `CHAIN_COMMAND_BLOCK` :
        // `new CommandBlock(..., true)` uniquement pour le bloc chaîne.
        auto: mode == CommandBlockMode::Chain,
        ..Default::default()
    })
}

/// Renseigne `facing` et `conditional` depuis l'état de bloc (utilisé à
/// l'import Java d'un block entity sans ces champs dans son NBT).
pub fn apply_block_state(data: &mut CommandBlockData, state: u16) {
    if let Some(facing) =
        crate::world::block::property(state, "facing")
    {
        data.facing = facing_from_property(facing);
    }
    data.conditional =
        crate::world::block::property(state, "conditional") == Some("true");
}

/// Origine d'une commande différée (retour d'exécution).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandSource {
    /// Commande d'un bloc de commande : le résultat alimente les chaînes.
    CommandBlock(Pos),
    /// Commande d'un wagonnet de bloc de commande (`MinecartCommandBlock`) :
    /// identifiant runtime du wagonnet (`Minecart::command_block_id`).
    MinecartCommandBlock(u64),
    /// Ligne d'une fonction de data pack (`/function`).
    Function,
}

/// Commande en attente d'exécution par l'application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCommand {
    pub source: CommandSource,
    pub command: String,
    /// Contexte d'appel de fonction (`QueuedFunction::call`) ; 0 hors fonction.
    pub function_call: u64,
    /// Profondeur d'appel dans la fonction (`QueuedFunction::depth`).
    pub function_depth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandBlockData {
    pub command: String,
    pub mode: CommandBlockMode,
    pub conditional: bool,
    /// « Always Active » Vanilla (`CommandBlock.auto`).
    pub always_active: bool,
    /// Alias historique de `always_active` (blocs générés par des structures).
    pub auto: bool,
    /// Direction Vanilla (0..5), sens de propagation de la chaîne.
    pub facing: u8,
    /// Résultats positifs cumulés (`CommandBlock.successCount`).
    pub success_count: i32,
    /// Résultat de la dernière exécution (condition des chaînes).
    pub last_success: bool,
    pub last_output: Option<String>,
    pub track_output: bool,
    /// `BaseCommandBlock.trackOutput`/`CustomName` (`@` par défaut).
    pub custom_name: Option<String>,
    /// `BaseCommandBlock.updateLastExecution` / `lastExecution`.
    pub update_last_execution: bool,
    pub last_execution: i64,
    /// `CommandBlockEntity` : alimentation redstone (`powered`) et
    /// `conditionMet` (condition de chaîne).
    pub powered: bool,
    pub condition_met: bool,
    /// Exécutions servies (diagnostic / tests).
    pub executions: u32,
}

impl Default for CommandBlockData {
    fn default() -> Self {
        Self {
            command: String::new(),
            mode: CommandBlockMode::Impulse,
            conditional: false,
            always_active: false,
            auto: false,
            facing: DIRECTION_UP,
            success_count: 0,
            last_success: false,
            last_output: None,
            track_output: true,
            custom_name: None,
            update_last_execution: true,
            last_execution: -1,
            powered: false,
            condition_met: false,
            executions: 0,
        }
    }
}

impl CommandBlockData {
    /// Bloc actif sans redstone (`Always Active` Vanilla).
    pub fn is_always_active(&self) -> bool {
        self.always_active || self.auto
    }
}

/// État transmis par l'écran d'édition (`ServerboundSetCommandBlockPacket` :
/// commande, mode, `trackOutput`, `conditional`, `automatic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandBlockEdit {
    pub command: String,
    pub track_output: bool,
    /// `CommandBlockEntity.Mode` (variante du bloc : impulse / repeating /
    /// chain).
    pub mode: CommandBlockMode,
    pub conditional: bool,
    /// `CommandBlockEntity.isAutomatic()` (bouton « Always Active » /
    /// « Needs Redstone »).
    pub autoexec: bool,
}

/// État de bloc correspondant à l'édition (`handleSetCommandBlock` :
/// `blockstate1.setValue(FACING, direction).setValue(CONDITIONAL,
/// conditional)`), à partir de l'état courant du bloc de commande.
pub fn edit_world_state(
    world: &crate::world::world::World,
    pos: Pos,
    edit: &CommandBlockEdit,
) -> Option<u16> {
    let old = world.get_state_world(pos.0, pos.1, pos.2);
    let old_block = crate::world::block::block_of_state(old);
    mode_for_block_name(crate::minecraft_data::block_name(old_block))?;
    let facing = crate::world::block::property(old, "facing").unwrap_or("north");
    let block_name = edit.mode.block_name();
    let block_id = u16::try_from(crate::minecraft_data::id_by_name(block_name)?).ok()?;
    crate::world::block::state_with(
        block_id,
        &[
            ("facing", facing),
            ("conditional", if edit.conditional { "true" } else { "false" }),
        ],
    )
}

/// Registre des blocs de commande actifs dans le monde.
/// Stocké hors du chunk pour éviter de surcharger les données de bloc.
#[derive(Debug, Default)]
pub struct CommandBlockRegistry {
    pub blocks: HashMap<Pos, CommandBlockData>,
    /// File d'exécution remplie par le système redstone (impulse).
    pub execution_queue: VecDeque<Pos>,
    /// Index trié des positions de mode `Repeating` : `due_executions` ne
    /// parcourt que ceux-ci au lieu de balayer tous les blocs de commande à
    /// chaque tick (`BTreeSet` donne l'ordre déterministe sans tri).
    repeating: BTreeSet<Pos>,
}

impl CommandBlockRegistry {
    /// Enregistre un bloc de commande à une position.
    pub fn register(&mut self, pos: Pos, data: CommandBlockData) {
        if data.mode == CommandBlockMode::Repeating {
            self.repeating.insert(pos);
        } else {
            self.repeating.remove(&pos);
        }
        self.blocks.insert(pos, data);
    }

    /// Vide le registre et la file d'exécution (changement de monde).
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.execution_queue.clear();
        self.repeating.clear();
    }

    /// Retire un bloc de commande (cassé).
    pub fn unregister(&mut self, pos: &Pos) {
        self.blocks.remove(pos);
        self.repeating.remove(pos);
    }

    /// Enregistre le bloc de commande posé d'après son état de bloc.
    pub fn register_from_state(&mut self, pos: Pos, state: u16) -> Option<CommandBlockData> {
        let data = data_for_state(state)?;
        self.register(pos, data.clone());
        Some(data)
    }

    /// Retourne les données d'un bloc de commande à une position.
    pub fn get(&self, pos: &Pos) -> Option<&CommandBlockData> {
        self.blocks.get(pos)
    }

    /// Mute les données d'un bloc de commande.
    pub fn get_mut(&mut self, pos: &Pos) -> Option<&mut CommandBlockData> {
        self.blocks.get_mut(pos)
    }

    /// Planifie l'exécution d'un bloc de commande (chaîne).
    pub fn queue_execution(&mut self, pos: Pos) {
        self.execution_queue.push_back(pos);
    }

    /// Traite un signal redstone : seul un bloc **impulse** s'arme (Vanilla,
    /// les blocs `chain` ne s'activent que par leur prédécesseur).
    pub fn on_impulse_signal(&mut self, pos: Pos) -> bool {
        match self.blocks.get(&pos) {
            Some(data) if data.mode == CommandBlockMode::Impulse => {
                self.queue_execution(pos);
                true
            }
            _ => false,
        }
    }

    /// `CommandBlockEntity.markConditionMet` : inconditionnel → vrai ; sinon
    /// le bloc de commande derrière (opposé au `facing`) doit avoir un
    /// `successCount > 0` après sa dernière exécution.
    pub fn condition_met(&self, pos: Pos) -> bool {
        let Some(data) = self.blocks.get(&pos) else {
            return false;
        };
        if !data.conditional {
            return true;
        }
        let off = direction_offset(data.facing);
        let behind = (pos.0 - off.0, pos.1 - off.1, pos.2 - off.2);
        self.blocks
            .get(&behind)
            .is_some_and(|prev| prev.success_count > 0)
    }

    /// `CommandBlock.neighborChanged` : mémorise `powered` et arme un bloc
    /// impulse sur front montant (hors Always Active et hors chaîne).
    /// Retourne `true` si une exécution a été mise en file.
    pub fn neighbor_changed(&mut self, pos: Pos, powered: bool) -> bool {
        let Some(data) = self.blocks.get(&pos) else {
            return false;
        };
        let rising = powered && !data.powered;
        let mode = data.mode;
        let always = data.is_always_active();
        let conditional = data.conditional;
        if let Some(data) = self.blocks.get_mut(&pos) {
            data.powered = powered;
        }
        if !rising || always || mode != CommandBlockMode::Impulse {
            return false;
        }
        let ok = self.condition_met(pos);
        if ok {
            if let Some(data) = self.blocks.get_mut(&pos) {
                data.condition_met = true;
            }
            self.execution_queue.push_back(pos);
            true
        } else {
            if let Some(data) = self.blocks.get_mut(&pos) {
                data.condition_met = false;
                if conditional {
                    data.success_count = 0;
                }
            }
            false
        }
    }

    /// `BaseCommandBlock.performCommand` : remet `successCount` à 0 avant
    /// l'exécution (le résultat est enregistré par [`Self::record_result`]).
    pub fn begin_command(&mut self, pos: Pos) {
        if let Some(data) = self.blocks.get_mut(&pos) {
            data.success_count = 0;
            data.last_output = None;
        }
    }

    /// Sortie analogique d'un bloc de commande (`successCount`, 0-15).
    pub fn analog_output(&self, pos: Pos) -> u8 {
        self.blocks
            .get(&pos)
            .map(|data| data.success_count.clamp(0, 15) as u8)
            .unwrap_or(0)
    }

    /// Positions à exécuter pour ce tick : blocs `repeating` actifs/powered
    /// (`conditionMet` évalué), puis file redstone (ordre déterministe,
    /// dédoublonné).
    pub fn due_executions(&mut self) -> Vec<Pos> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        // Index trié des seuls blocs `Repeating` : ordre `(x, y, z)` identique
        // au tri de l'ancien balayage complet de `blocks`.
        for &pos in &self.repeating {
            let Some(data) = self.blocks.get(&pos) else {
                continue;
            };
            if !(data.is_always_active() || data.powered) {
                continue;
            }
            if !self.condition_met(pos) {
                if let Some(data) = self.blocks.get_mut(&pos) {
                    data.condition_met = false;
                    if data.conditional {
                        data.success_count = 0;
                    }
                }
                continue;
            }
            if let Some(data) = self.blocks.get_mut(&pos) {
                data.condition_met = true;
            }
            if seen.insert(pos) {
                out.push(pos);
            }
        }
        while let Some(pos) = self.execution_queue.pop_front() {
            // Un bloc cassé entre-temps ne s'exécute pas.
            if self.blocks.contains_key(&pos) && seen.insert(pos) {
                out.push(pos);
            }
        }
        out
    }

    /// Commande d'un bloc (sans `/`, espaces retirés) ; `None` si vide.
    pub fn command_at(&self, pos: Pos) -> Option<String> {
        let data = self.blocks.get(&pos)?;
        let command = data.command.trim();
        if command.is_empty() {
            return None;
        }
        Some(command.strip_prefix('/').unwrap_or(command).to_string())
    }

    /// Enregistre le résultat d'une exécution (`successCount`).
    pub fn record_result(&mut self, pos: Pos, success: bool) {
        if let Some(data) = self.blocks.get_mut(&pos) {
            data.executions += 1;
            data.last_success = success;
            if success {
                data.success_count += 1;
            }
        }
    }

    /// Bloc `chain` suivant dans la direction du bloc exécuté, si la condition
    /// est remplie (`conditional` → l'exécution précédente doit avoir réussi).
    pub fn next_chain_block(&self, pos: Pos, success: bool) -> Option<Pos> {
        let facing = self.blocks.get(&pos)?.facing;
        let offset = direction_offset(facing);
        if offset == (0, 0, 0) {
            return None;
        }
        let next = offset_pos(pos, offset);
        match self.blocks.get(&next) {
            Some(data) if data.mode == CommandBlockMode::Chain => {
                if data.conditional && !success {
                    None
                } else {
                    Some(next)
                }
            }
            _ => None,
        }
    }

    // ── Édition (`CommandBlockEditScreen` / `BaseCommandBlock`) ────────────

    /// `BaseCommandBlock.setCommand` : remplace la commande et remet
    /// `successCount` à 0.
    pub fn set_command(&mut self, pos: Pos, command: &str) -> bool {
        let Some(data) = self.blocks.get_mut(&pos) else {
            return false;
        };
        data.command = command.to_string();
        data.success_count = 0;
        true
    }

    /// `BaseCommandBlock.setTrackOutput`.
    pub fn set_track_output(&mut self, pos: Pos, track: bool) -> bool {
        let Some(data) = self.blocks.get_mut(&pos) else {
            return false;
        };
        data.track_output = track;
        true
    }

    /// `BaseCommandBlock.setLastOutput(None)`.
    pub fn set_last_output(&mut self, pos: Pos, output: Option<String>) -> bool {
        let Some(data) = self.blocks.get_mut(&pos) else {
            return false;
        };
        data.last_output = output;
        true
    }

    /// `CommandBlockEntity.setAutomatic`. L'alias historique `always_active`
    /// est maintenu égal à `auto` par l'édition.
    pub fn set_automatic(&mut self, pos: Pos, auto: bool) -> bool {
        let Some(data) = self.blocks.get_mut(&pos) else {
            return false;
        };
        data.auto = auto;
        data.always_active = auto;
        true
    }

    /// `CommandBlockEntity.setPowered`.
    pub fn set_powered(&mut self, pos: Pos, powered: bool) -> bool {
        let Some(data) = self.blocks.get_mut(&pos) else {
            return false;
        };
        data.powered = powered;
        true
    }

    /// État initial de l'écran d'édition (`CommandBlockEditScreen.updateGui`).
    pub fn edit_snapshot(&self, pos: Pos) -> Option<CommandBlockEdit> {
        let data = self.blocks.get(&pos)?;
        Some(CommandBlockEdit {
            command: data.command.clone(),
            track_output: data.track_output,
            mode: data.mode,
            conditional: data.conditional,
            autoexec: data.is_always_active(),
        })
    }

    /// Applique l'édition (`handleSetCommandBlock`) : `setCommand` (reset
    /// `successCount`), `setTrackOutput` (+ `setLastOutput(null)` si décoché),
    /// mode, `conditional`, `setAutomatic`. Retourne `Some(mode_changed)`
    /// (`onModeSwitch`), `None` si aucun bloc de commande à `pos`.
    pub fn apply_edit(&mut self, pos: Pos, edit: &CommandBlockEdit) -> Option<bool> {
        let old_mode = self.blocks.get(&pos)?.mode;
        let data = self.blocks.get_mut(&pos)?;
        data.command = edit.command.clone();
        data.success_count = 0;
        data.track_output = edit.track_output;
        if !edit.track_output {
            data.last_output = None;
        }
        data.mode = edit.mode;
        data.conditional = edit.conditional;
        data.auto = edit.autoexec;
        data.always_active = edit.autoexec;
        if old_mode != edit.mode {
            if edit.mode == CommandBlockMode::Repeating {
                self.repeating.insert(pos);
            } else {
                self.repeating.remove(&pos);
            }
        }
        Some(old_mode != edit.mode)
    }

    /// Nombre de blocs enregistrés.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

fn tag_bool_field(tag: &Tag, key: &str, default: bool) -> bool {
    match tag.get(key) {
        Some(Tag::Byte(v)) => *v != 0,
        Some(Tag::Short(v)) => *v != 0,
        Some(Tag::Int(v)) => *v != 0,
        _ => default,
    }
}

fn tag_i32_field(tag: &Tag, key: &str) -> Option<i32> {
    match tag.get(key) {
        Some(Tag::Byte(v)) => Some(i32::from(*v)),
        Some(Tag::Short(v)) => Some(i32::from(*v)),
        Some(Tag::Int(v)) => Some(*v),
        Some(Tag::Long(v)) => i32::try_from(*v).ok(),
        _ => None,
    }
}

fn tag_i64_field(tag: &Tag, key: &str) -> Option<i64> {
    match tag.get(key) {
        Some(Tag::Byte(v)) => Some(i64::from(*v)),
        Some(Tag::Short(v)) => Some(i64::from(*v)),
        Some(Tag::Int(v)) => Some(i64::from(*v)),
        Some(Tag::Long(v)) => Some(*v),
        _ => None,
    }
}

/// `BaseCommandBlock.save` : écrit les champs communs (commande, résultat,
/// nom, suivi de sortie, dernière exécution) dans un compound existant.
/// Utilisé par les blocs de commande et `MinecartCommandBlock.addAdditionalSaveData`.
pub fn write_base_command_nbt(tag: &mut Tag, data: &CommandBlockData) {
    tag.set("Command", Tag::String(data.command.clone()));
    tag.set("SuccessCount", Tag::Int(data.success_count));
    tag.set(
        "CustomName",
        Tag::String(crate::minecraft_data::component_json_text(
            data.custom_name.as_deref().unwrap_or("@"),
        )),
    );
    tag.set("TrackOutput", Tag::Byte(data.track_output as i8));
    if data.track_output {
        if let Some(output) = &data.last_output {
            tag.set(
                "LastOutput",
                Tag::String(crate::minecraft_data::component_json_text(output)),
            );
        } else {
            tag.remove("LastOutput");
        }
    } else {
        tag.remove("LastOutput");
    }
    tag.set(
        "UpdateLastExecution",
        Tag::Byte(data.update_last_execution as i8),
    );
    if data.update_last_execution && data.last_execution > 0 {
        tag.set("LastExecution", Tag::Long(data.last_execution));
    } else {
        tag.remove("LastExecution");
    }
}

/// `BaseCommandBlock.load` : relit les champs communs depuis un compound.
pub fn read_base_command_nbt(tag: &Tag) -> CommandBlockData {
    let mut data = CommandBlockData {
        command: tag
            .get("Command")
            .and_then(Tag::as_str)
            .unwrap_or("")
            .to_string(),
        success_count: tag_i32_field(tag, "SuccessCount").unwrap_or(0),
        track_output: tag_bool_field(tag, "TrackOutput", true),
        custom_name: tag
            .get("CustomName")
            .and_then(Tag::as_str)
            .map(crate::minecraft_data::component_plain_text)
            .filter(|name| name != "@"),
        update_last_execution: tag_bool_field(tag, "UpdateLastExecution", true),
        ..Default::default()
    };
    if data.track_output {
        data.last_output = tag
            .get("LastOutput")
            .and_then(Tag::as_str)
            .map(crate::minecraft_data::component_plain_text);
    }
    if data.update_last_execution {
        data.last_execution = tag_i64_field(tag, "LastExecution").unwrap_or(-1);
    }
    data
}

/// `CommandBlockEntity.saveAdditional` + `BaseCommandBlock.save` :
/// `saveWithFullMetadata` (id/x/y/z, `Command`, `SuccessCount`, `CustomName`,
/// `TrackOutput`, `LastOutput`, `UpdateLastExecution`, `LastExecution`,
/// `powered`, `conditionMet`, `auto`). Repart du compound d'origine si l'id
/// correspond pour conserver les champs inconnus.
pub fn to_anvil(
    original: Option<&Tag>,
    pos: Pos,
    data: &CommandBlockData,
) -> Tag {
    let id = data.mode.java_id();
    let same_id = original
        .and_then(|t| t.get("id"))
        .and_then(Tag::as_str)
        == Some(id);
    let mut tag = if same_id {
        original
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()))
    } else {
        Tag::Compound(Vec::new())
    };
    tag.set("id", Tag::String(id.to_string()));
    tag.set("x", Tag::Int(pos.0));
    tag.set("y", Tag::Int(pos.1 - 64));
    tag.set("z", Tag::Int(pos.2));
    write_base_command_nbt(&mut tag, data);
    tag.set("powered", Tag::Byte(data.powered as i8));
    tag.set("conditionMet", Tag::Byte(data.condition_met as i8));
    tag.set("auto", Tag::Byte(data.auto as i8));
    tag
}

/// `CommandBlockEntity.load` + `BaseCommandBlock.load` depuis un compound
/// Java. `facing`/`conditional` (blockstate) sont renseignés ensuite par
/// `apply_block_state`.
pub fn from_anvil(id: &str, tag: &Tag) -> Option<CommandBlockData> {
    let mode = mode_for_java_id(id)?;
    let mut data = read_base_command_nbt(tag);
    data.mode = mode;
    data.facing = DIRECTION_NORTH;
    data.powered = tag_bool_field(tag, "powered", false);
    data.condition_met = tag_bool_field(tag, "conditionMet", false);
    data.auto = tag_bool_field(tag, "auto", false);
    Some(data)
}

/// Sérialise un bloc de commande dans `block_entities.json`
/// (`SavedBlockEntity.kind` = `command_block` / `chain_command_block` /
/// `repeating_command_block`).
pub fn to_saved(pos: Pos, data: &CommandBlockData) -> crate::saves::SavedBlockEntity {
    let mut values = HashMap::new();
    values.insert("success_count".to_string(), data.success_count as i64);
    values.insert("facing".to_string(), data.facing as i64);
    values.insert("conditional".to_string(), data.conditional as i64);
    values.insert("always_active".to_string(), data.always_active as i64);
    values.insert("auto".to_string(), data.auto as i64);
    values.insert("track_output".to_string(), data.track_output as i64);
    values.insert("powered".to_string(), data.powered as i64);
    values.insert("condition_met".to_string(), data.condition_met as i64);
    values.insert(
        "update_last_execution".to_string(),
        data.update_last_execution as i64,
    );
    values.insert("last_execution".to_string(), data.last_execution);
    let mut extra = HashMap::new();
    extra.insert(
        "command".to_string(),
        serde_json::Value::String(data.command.clone()),
    );
    if let Some(name) = &data.custom_name {
        extra.insert(
            "custom_name".to_string(),
            serde_json::Value::String(name.clone()),
        );
    }
    if let Some(output) = &data.last_output {
        extra.insert(
            "last_output".to_string(),
            serde_json::Value::String(output.clone()),
        );
    }
    crate::saves::SavedBlockEntity {
        pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
        kind: data.mode.block_name().to_string(),
        slots: Vec::new(),
        data: values,
        metas: Vec::new(),
        extra,
    }
}

/// Relit une entrée `SavedBlockEntity` de bloc de commande (`None` si le
/// `kind` n'est pas un des trois blocs de commande).
pub fn from_saved(
    saved: &crate::saves::SavedBlockEntity,
) -> Option<(Pos, CommandBlockData)> {
    let mode = mode_for_block_name(&saved.kind)?;
    let pos = (
        i32::try_from(saved.pos[0]).ok()?,
        i32::try_from(saved.pos[1]).ok()?,
        i32::try_from(saved.pos[2]).ok()?,
    );
    let value = |key: &str, default: i64| {
        saved.data.get(key).copied().unwrap_or(default)
    };
    let mut data = CommandBlockData {
        mode,
        command: saved
            .extra
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        success_count: value("success_count", 0) as i32,
        facing: u8::try_from(value("facing", DIRECTION_NORTH as i64)).unwrap_or(DIRECTION_NORTH),
        conditional: value("conditional", 0) != 0,
        always_active: value("always_active", 0) != 0,
        auto: value("auto", (mode == CommandBlockMode::Chain) as i64) != 0,
        track_output: value("track_output", 1) != 0,
        custom_name: saved
            .extra
            .get("custom_name")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        last_output: saved
            .extra
            .get("last_output")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        update_last_execution: value("update_last_execution", 1) != 0,
        last_execution: value("last_execution", -1),
        powered: value("powered", 0) != 0,
        condition_met: value("condition_met", 0) != 0,
        ..Default::default()
    };
    if !data.update_last_execution {
        data.last_execution = -1;
    }
    Some((pos, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeating(pos: Pos) -> CommandBlockData {
        CommandBlockData {
            command: "/say hi".to_string(),
            mode: CommandBlockMode::Repeating,
            always_active: true,
            ..Default::default()
        }
    }

    #[test]
    fn repeating_toujours_actif_s_execute_a_chaque_tick() {
        let mut registry = CommandBlockRegistry::default();
        registry.register((1, 64, 1), repeating((1, 64, 1)));
        registry.register(
            (2, 64, 1),
            CommandBlockData {
                command: "say off".to_string(),
                mode: CommandBlockMode::Repeating,
                ..Default::default()
            },
        );

        assert_eq!(registry.due_executions(), vec![(1, 64, 1)]);
        // L'appel suivant sert le tick suivant : le bloc repeating est de
        // nouveau dû, la file redstone reste vide.
        assert_eq!(registry.due_executions(), vec![(1, 64, 1)]);
        assert!(registry.execution_queue.is_empty());
        assert_eq!(registry.command_at((1, 64, 1)).as_deref(), Some("say hi"));
    }

    #[test]
    fn signal_redstone_arme_uniquement_un_impulse() {
        let mut registry = CommandBlockRegistry::default();
        registry.register(
            (0, 0, 0),
            CommandBlockData {
                mode: CommandBlockMode::Impulse,
                ..Default::default()
            },
        );
        registry.register(
            (0, 0, 1),
            CommandBlockData {
                mode: CommandBlockMode::Chain,
                ..Default::default()
            },
        );
        assert!(registry.on_impulse_signal((0, 0, 0)));
        assert!(!registry.on_impulse_signal((0, 0, 1)));
        assert_eq!(registry.due_executions(), vec![(0, 0, 0)]);
    }

    #[test]
    fn chain_suit_la_direction_et_la_condition() {
        let mut registry = CommandBlockRegistry::default();
        registry.register(
            (0, 0, 0),
            CommandBlockData {
                mode: CommandBlockMode::Impulse,
                facing: DIRECTION_SOUTH,
                ..Default::default()
            },
        );
        registry.register(
            (0, 0, 1),
            CommandBlockData {
                mode: CommandBlockMode::Chain,
                conditional: true,
                facing: DIRECTION_SOUTH,
                ..Default::default()
            },
        );
        registry.register(
            (0, 0, 2),
            CommandBlockData {
                mode: CommandBlockMode::Chain,
                ..Default::default()
            },
        );

        // Chaîne conditionnelle : pas de suite sans succès.
        assert_eq!(registry.next_chain_block((0, 0, 0), false), None);
        assert_eq!(registry.next_chain_block((0, 0, 0), true), Some((0, 0, 1)));
        // Bloc inconditionnel : toujours la suite.
        assert_eq!(registry.next_chain_block((0, 0, 1), false), Some((0, 0, 2)));
        // Fin de chaîne.
        assert_eq!(registry.next_chain_block((0, 0, 2), true), None);
    }

    #[test]
    fn resultat_met_a_jour_les_compteurs() {
        let mut registry = CommandBlockRegistry::default();
        registry.register(
            (0, 0, 0),
            CommandBlockData {
                mode: CommandBlockMode::Impulse,
                ..Default::default()
            },
        );
        registry.record_result((0, 0, 0), true);
        registry.record_result((0, 0, 0), false);
        let data = registry.get(&(0, 0, 0)).expect("bloc enregistré");
        assert_eq!(data.executions, 2);
        assert_eq!(data.success_count, 1);
        assert!(!data.last_success);
    }

    #[test]
    fn mode_nbt_aller_retour() {
        for mode in [
            CommandBlockMode::Impulse,
            CommandBlockMode::Chain,
            CommandBlockMode::Repeating,
        ] {
            assert_eq!(CommandBlockMode::from_nbt_name(mode.nbt_name()), Some(mode));
        }
        assert_eq!(CommandBlockMode::from_nbt_name("unknown"), None);
    }

    #[test]
    fn data_for_state_modes_facing_et_auto() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block::state_with;
        for (name, mode, auto) in [
            ("command_block", CommandBlockMode::Impulse, false),
            ("chain_command_block", CommandBlockMode::Chain, true),
            ("repeating_command_block", CommandBlockMode::Repeating, false),
        ] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            let state = state_with(
                id,
                &[("facing", "east"), ("conditional", "true")],
            )
            .unwrap();
            let data = data_for_state(state).expect("état de bloc de commande");
            assert_eq!(data.mode, mode);
            assert_eq!(data.facing, DIRECTION_EAST);
            assert!(data.conditional);
            assert_eq!(data.auto, auto, "{name}");
            assert_eq!(data.command, "");
        }
        assert!(data_for_state(0).is_none());
    }

    #[test]
    fn neighbor_changed_condition_power_et_repeating() {
        let mut reg = CommandBlockRegistry::default();
        reg.register(
            (-1, 0, 0),
            CommandBlockData {
                command: "say prev".into(),
                ..Default::default()
            },
        );
        reg.register(
            (0, 0, 0),
            CommandBlockData {
                command: "say cond".into(),
                conditional: true,
                facing: DIRECTION_EAST,
                ..Default::default()
            },
        );
        // Impulse conditionnel : le bloc derrière n'a pas encore réussi.
        assert!(!reg.neighbor_changed((0, 0, 0), true));
        assert!(reg.due_executions().is_empty());
        reg.get_mut(&(-1, 0, 0)).unwrap().success_count = 1;
        reg.neighbor_changed((0, 0, 0), false);
        assert!(reg.neighbor_changed((0, 0, 0), true));
        assert_eq!(reg.due_executions(), vec![(0, 0, 0)]);
        // Redescendre puis remonter ne ré-arme qu'au front montant.
        reg.neighbor_changed((0, 0, 0), false);
        assert!(reg.neighbor_changed((0, 0, 0), true));
        assert_eq!(reg.due_executions(), vec![(0, 0, 0)]);

        // Repeating : s'exécute chaque tick tant que `powered` (ou auto).
        reg.register(
            (2, 0, 0),
            CommandBlockData {
                command: "say rep".into(),
                mode: CommandBlockMode::Repeating,
                ..Default::default()
            },
        );
        assert!(reg.due_executions().is_empty());
        reg.neighbor_changed((2, 0, 0), true);
        assert_eq!(reg.due_executions(), vec![(2, 0, 0)]);
        assert_eq!(reg.due_executions(), vec![(2, 0, 0)]);
        reg.neighbor_changed((2, 0, 0), false);
        assert!(reg.due_executions().is_empty());
    }

    /// L'index `repeating` suit `register` (remplacement de mode),
    /// `apply_edit` (changement de mode via l'écran) et `unregister`.
    #[test]
    fn index_repeating_suit_register_edit_et_unregister() {
        let mut reg = CommandBlockRegistry::default();
        let pos = (1, 2, 3);
        reg.register(
            pos,
            CommandBlockData {
                command: "say rep".into(),
                mode: CommandBlockMode::Repeating,
                auto: true,
                ..Default::default()
            },
        );
        assert_eq!(reg.due_executions(), vec![pos]);
        // Remplacement par une variante impulse : l'index ne le liste plus.
        reg.register(
            pos,
            CommandBlockData {
                command: "say imp".into(),
                ..Default::default()
            },
        );
        assert!(reg.due_executions().is_empty());
        // Édition vers repeating via `apply_edit` : de nouveau exécuté.
        let edit = CommandBlockEdit {
            command: "say edit".into(),
            mode: CommandBlockMode::Repeating,
            track_output: true,
            conditional: false,
            autoexec: true,
        };
        assert_eq!(reg.apply_edit(pos, &edit), Some(true));
        assert_eq!(reg.due_executions(), vec![pos]);
        // Retrait : plus aucune exécution.
        reg.unregister(&pos);
        assert!(reg.due_executions().is_empty());
    }

    #[test]
    fn anvil_et_persistance_native_conserve_les_champs() {
        let mut data = CommandBlockData {
            mode: CommandBlockMode::Chain,
            command: "say hi".into(),
            success_count: 1,
            custom_name: Some("Commande".into()),
            track_output: true,
            last_output: Some("ok".into()),
            update_last_execution: true,
            last_execution: 42,
            powered: true,
            condition_met: true,
            auto: true,
            facing: DIRECTION_WEST,
            conditional: true,
            ..Default::default()
        };
        let original = Tag::Compound(vec![
            (
                "id".into(),
                Tag::String("minecraft:chain_command_block".into()),
            ),
            ("UnknownKeep".into(), Tag::String("ok".into())),
        ]);
        let tag = to_anvil(Some(&original), (1, 100, 2), &data);
        assert_eq!(
            tag.get("id").and_then(Tag::as_str),
            Some("minecraft:chain_command_block")
        );
        assert_eq!(tag.get("x").and_then(Tag::as_i32), Some(1));
        assert_eq!(tag.get("y").and_then(Tag::as_i32), Some(36));
        assert_eq!(tag.get("z").and_then(Tag::as_i32), Some(2));
        assert_eq!(tag.get("Command").and_then(Tag::as_str), Some("say hi"));
        assert_eq!(tag.get("SuccessCount").and_then(Tag::as_i32), Some(1));
        assert_eq!(
            tag.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        assert_eq!(tag.get("LastExecution"), Some(&Tag::Long(42)));
        let back = from_anvil("minecraft:chain_command_block", &tag).unwrap();
        assert_eq!(back.mode, data.mode);
        assert_eq!(back.command, data.command);
        assert_eq!(back.success_count, data.success_count);
        assert_eq!(back.custom_name, data.custom_name);
        assert_eq!(back.track_output, data.track_output);
        assert_eq!(back.last_output, data.last_output);
        assert_eq!(back.update_last_execution, data.update_last_execution);
        assert_eq!(back.last_execution, data.last_execution);
        assert_eq!(back.powered, data.powered);
        assert_eq!(back.condition_met, data.condition_met);
        assert_eq!(back.auto, data.auto);
        // `facing`/`conditional` viennent du blockstate (`apply_block_state`).
        assert_eq!(back.facing, DIRECTION_NORTH);
        assert!(!back.conditional);

        data.executions = 0;
        let saved = to_saved((3, 100, 4), &data);
        assert_eq!(saved.kind, "chain_command_block");
        let (pos, restored) = from_saved(&saved).expect("bloc de commande sauvé");
        assert_eq!(pos, (3, 100, 4));
        assert_eq!(restored, data);
    }

    /// Écran d'édition : snapshot, `setCommand` (reset `successCount`),
    /// `setTrackOutput` + effacement de `LastOutput` si décoché,
    /// `setAutomatic`, `setPowered`, mode/conditional, état de bloc changé.
    #[test]
    fn edition_du_bloc_de_commande_et_mode_switch() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let pos = (5, 64, 5);
        let mut reg = CommandBlockRegistry::default();
        reg.register(
            pos,
            CommandBlockData {
                command: "say avant".into(),
                mode: CommandBlockMode::Impulse,
                facing: DIRECTION_EAST,
                success_count: 3,
                track_output: true,
                last_output: Some("ok".into()),
                ..Default::default()
            },
        );
        let snap = reg.edit_snapshot(pos).expect("snapshot");
        assert_eq!(snap.command, "say avant");
        assert!(snap.track_output);
        assert_eq!(snap.mode, CommandBlockMode::Impulse);
        assert!(!snap.conditional);
        assert!(!snap.autoexec);
        assert!(reg.edit_snapshot((0, 0, 0)).is_none());

        // `setCommand` remet successCount à 0 (BaseCommandBlock.setCommand).
        assert!(reg.set_command(pos, "say apres"));
        assert_eq!(reg.get(&pos).unwrap().command, "say apres");
        assert_eq!(reg.get(&pos).unwrap().success_count, 0);
        assert!(reg.set_track_output(pos, false));
        assert!(!reg.get(&pos).unwrap().track_output);
        assert!(reg.set_automatic(pos, true));
        assert!(reg.set_powered(pos, true));
        assert!(reg.get(&pos).unwrap().is_always_active());
        assert!(reg.get(&pos).unwrap().powered);

        // `handleSetCommandBlock` : mode Repeating + conditional + autoexec,
        // décoché → `last_output` effacé, `mode_changed` = true.
        let edit = CommandBlockEdit {
            command: "say final".into(),
            track_output: false,
            mode: CommandBlockMode::Repeating,
            conditional: true,
            autoexec: true,
        };
        assert_eq!(reg.apply_edit(pos, &edit), Some(true));
        let data = reg.get(&pos).unwrap();
        assert_eq!(data.command, "say final");
        assert_eq!(data.success_count, 0);
        assert!(!data.track_output);
        assert!(data.last_output.is_none());
        assert_eq!(data.mode, CommandBlockMode::Repeating);
        assert!(data.conditional);
        assert!(data.auto && data.always_active);
        // Même mode → pas de mode switch.
        assert_eq!(reg.apply_edit(pos, &edit), Some(false));
        // `setLastOutput(None)` direct.
        reg.set_last_output(pos, Some("out".into()));
        assert_eq!(reg.get(&pos).unwrap().last_output.as_deref(), Some("out"));

        // État de bloc : variante choisie, `facing` conservé, `conditional`.
        let mut world = crate::world::world::World::with_seed(3);
        world
            .chunks
            .insert((0, 0), std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            )));
        let block = crate::minecraft_data::id_by_name("command_block").unwrap();
        let state = crate::world::block::state_with(
            block,
            &[("facing", "east"), ("conditional", "false")],
        )
        .unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, state);
        let new_state = edit_world_state(&world, pos, &edit).expect("état édité");
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(new_state)),
            "repeating_command_block"
        );
        assert_eq!(
            crate::world::block::property(new_state, "facing"),
            Some("east")
        );
        assert_eq!(
            crate::world::block::property(new_state, "conditional"),
            Some("true")
        );
        // Bloc non-command block : pas d'état édité.
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, stone);
        assert!(edit_world_state(&world, pos, &edit).is_none());
    }
}
