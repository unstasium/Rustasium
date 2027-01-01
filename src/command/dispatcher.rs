// command/dispatcher.rs — Arbre de commandes façon Brigadier
// (`CommandDispatcher` + `CommandSyntaxException`, Brigadier 1.1.8 / 1.20.1).
//
// Reproduit le comportement observable de Vanilla :
//   - `parseNodes` : match des littéraux et des arguments (`getRelevantNodes`,
//     littéraux lus via `readUnquotedString`), avec potentiels triés
//     (parse complet d'abord, puis sans exceptions) ;
//   - `execute(parse)` : si l'entrée n'est pas entièrement consommée,
//     une seule exception d'enfant est relayée, sinon `Unknown or incomplete
//     command` (rien n'a matché) ou `Incorrect argument for command` ;
//   - suggestions du Tab (`getCompletionSuggestions` + `findSuggestionContext`) :
//     littéraux du nœud courant, `SuggestionsProvider` par type d'argument
//     (items **et tags `#minecraft:…`**, blocs, entités, alias de mode de jeu,
//     coordonnées `~`/`^`, …), filtrage insensible à la casse
//     (`matchesSubStr`) et intervalle remplacé (`Suggestions.getRange`) ;
//   - cycle du client Vanilla ([`TabCompleter`]) : le premier Tab complète au
//     préfixe commun, les suivants bouclent sur les candidats ;
//   - usages « intelligents » de `/help` (`getSmartUsage`).
use std::cmp::Ordering;
use std::collections::HashMap;

use super::components::TextSegment;
use super::parser::{Coordinates, ResourceLocation, ResourceOrTag, StringReader};
use super::types::{matches_substr, ArgValue, ArgumentType, GameMode, SuggestionCtx, Weather};

/// Résout une clé de traduction (repli en dur, identique à `en_us.json`).
fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// `CommandSyntaxException` : message + position fautive (`<--[HERE]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSyntaxException {
    /// Message brut (`getRawMessage`).
    pub message: String,
    /// Curseur de l'erreur (`getCursor`), `None` = erreur sans contexte.
    pub cursor: Option<usize>,
    /// Entrée analysée (`getInput`), `None` = erreur sans contexte.
    pub input: Option<String>,
}

impl CommandSyntaxException {
    /// Exception sans contexte (ex. `ERROR_INVALID_UNIT.create()`).
    pub fn simple(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cursor: None,
            input: None,
        }
    }

    /// Exception avec contexte (`createWithContext`).
    pub fn at(message: impl Into<String>, input: &str, cursor: usize) -> Self {
        Self {
            message: message.into(),
            cursor: Some(cursor.min(input.len())),
            input: Some(input.to_string()),
        }
    }

    /// Exception pointant sur le curseur du lecteur.
    pub fn from_reader(message: impl Into<String>, reader: &StringReader) -> Self {
        Self::at(message, reader.input(), reader.cursor())
    }

    /// Ligne de contexte Vanilla (`Commands.performCommand`) : renvoie
    /// `(préfixe gris, reste souligné rouge)` — le `<--[HERE]` est ajouté
    /// par l'appelant.
    pub fn context_parts(&self) -> Option<(String, String)> {
        let (input, cursor) = (self.input.as_deref()?, self.cursor?);
        let j = floor_boundary(input, cursor);
        let mut prefix = String::new();
        if j > 10 {
            prefix.push_str("...");
        }
        let start = floor_boundary(input, j.saturating_sub(10));
        prefix.push_str(&input[start..j]);
        Some((prefix, input[j..].to_string()))
    }
}

/// Arrondit un index d'octet à la frontière de caractère inférieure.
fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Fonction d'exécution d'un nœud (`Command` de Brigadier).
pub type CommandFn = fn(&mut crate::App, &mut Context) -> Result<i32, CommandSyntaxException>;

/// Nœud matché et étendue de son token (`ParsedCommandNode` de Brigadier).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextNode {
    /// Indice du nœud dans l'arène.
    pub node: usize,
    /// Nom du nœud (littéral ou argument).
    pub name: String,
    /// Début du token (`StringRange.getStart`).
    pub start: usize,
    /// Fin du token (`StringRange.getEnd`).
    pub end: usize,
}

/// Opération de modification de la source d'exécution (`/execute`).
///
/// Chaque opération garde le **nom de l'argument** déjà parsé : les valeurs
/// (coordonnées `~`, rotations…) sont résolues à l'exécution, dans l'ordre de
/// la chaîne, exactement comme les `RedirectModifier` de Brigadier.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceOp {
    /// `as <targets>` : change l'entité source (seul le joueur local existe).
    As(String),
    /// `at <targets>` : position + rotation de l'entité.
    At(String),
    /// `positioned <pos>`.
    Positioned(Coordinates),
    /// `positioned as <targets>` : `withPosition(entity.position())` (fork).
    PositionedAs(String),
    /// `positioned in <dimension>` (`CommandSourceStack.withLevel`).
    PositionedIn(String),
    /// `positioned over <heightmap>` : Y = première place disponible de la
    /// colonne (`ServerLevel.getHeight(Heightmap.Types, x, z)`).
    PositionedOver(String),
    /// `on <relation>` : `fork` sur l'entité source (`ExecuteCommand`).
    On(Relation),
    /// `rotated <rot>`.
    Rotated(crate::command::parser::Coord, crate::command::parser::Coord),
    /// `rotated as <targets>` : `withRotation(entity.getRotationVector())` (fork).
    RotatedAs(String),
    /// `facing <pos>`.
    FacingPos(Coordinates),
    /// `facing entity <targets> <anchor>`.
    FacingEntity(String, String),
    /// `align <axes>` (floor des axes indiqués).
    Align(String),
    /// `anchored <feet|eyes>`.
    Anchored(String),
    /// `summon <entity>` : crée l'entité à la position de la source et
    /// remplace l'entité source (`ExecuteCommand.spawnEntityAndRedirect`).
    Summon(String),
}

/// Comparateur de score (`/execute if score … <op> …`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreOp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Condition d'un `/execute if|unless`.
#[derive(Clone, Debug, PartialEq)]
pub enum ConditionKind {
    /// `if block <pos> <prédicat>` (`BlockPredicateArgument` : bloc ou tag,
    /// propriétés, NBT).
    Block {
        pos: Coordinates,
        block: super::block_predicate::BlockPredicate,
    },
    Blocks {
        start: Coordinates,
        end: Coordinates,
        destination: Coordinates,
        masked: bool,
    },
    Entity { targets: String },
    Score {
        target: String,
        target_objective: String,
        op: ScoreOp,
        source: String,
        source_objective: String,
    },
    ScoreMatches {
        target: String,
        objective: String,
        min: Option<i32>,
        max: Option<i32>,
    },
    /// `if data <block|entity|storage> <cible> <chemin>` (NBT disponible).
    Data {
        target: DataTargetRef,
        path: String,
    },
    /// `if loaded <pos>` (`ExecuteCommand.isChunkLoaded`).
    Loaded(Coordinates),
    /// `if dimension <dimension>` (`DimensionArgument`).
    Dimension(String),
    /// `if biome <pos> <biome>` (`ResourceOrTagArgument`, tag `#ns:nom`).
    Biome {
        pos: Coordinates,
        biome: String,
    },
    /// `if predicate <id>` (`predicate.unknown` si absent du data pack).
    Predicate {
        id: String,
    },
}

/// Source d'un accès NBT (`DataCommands.DataProvider`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataTargetKind {
    Block,
    Entity,
    Storage,
}

/// Cible résolue d'une condition `if data` (valeurs figées au parse).
#[derive(Clone, Debug, PartialEq)]
pub enum DataTargetRef {
    Block(Coordinates),
    Entity(String),
    Storage(String),
}

/// Condition éventuellement niée (`unless`).
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub negate: bool,
    pub kind: ConditionKind,
}

/// Destination d'un `/execute store`.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreKind {
    /// `store (result|success) score <targets> <objective>`.
    Score {
        targets: String,
        objective: String,
        result: bool,
    },
    /// `store (result|success) <block|entity|storage> <cible> <path> <type>
    /// <scale>` (`ExecuteCommand.storeData`, écriture NBT).
    Data {
        target: DataTargetRef,
        path: String,
        dtype: StoreDataType,
        scale: f64,
        result: bool,
    },
    /// `store (result|success) bossbar <id> value|max`
    /// (`ExecuteCommand.storeValue(source, CustomBossEvent, …)`).
    BossBar {
        id: String,
        /// `true` = `max`, `false` = `value`.
        max: bool,
        result: bool,
    },
}

/// Type de tag écrit par un `/execute store … <type> <scale>`
/// (`int`/`float`/`short`/`long`/`double`/`byte` de `ExecuteCommand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreDataType {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
}

impl StoreDataType {
    /// `IntFunction<Tag>` de `storeData` : `(int)(valeur × scale)` puis la
    /// conversion de type Java (`byte`/`short` : `(byte)(int)…`).
    pub fn tag_of(&self, value: i32, scale: f64) -> mc_anvil::nbt::Tag {
        let scaled = value as f64 * scale;
        match self {
            StoreDataType::Byte => mc_anvil::nbt::Tag::Byte(scaled as i32 as i8),
            StoreDataType::Short => mc_anvil::nbt::Tag::Short(scaled as i32 as i16),
            StoreDataType::Int => mc_anvil::nbt::Tag::Int(scaled as i32),
            StoreDataType::Long => mc_anvil::nbt::Tag::Long(scaled as i64),
            StoreDataType::Float => mc_anvil::nbt::Tag::Float(scaled as f32),
            StoreDataType::Double => mc_anvil::nbt::Tag::Double(scaled),
        }
    }
}

/// Relation d'une entité source (`/execute on <relation>`).
///
/// Les variantes correspondent aux `instanceof` de
/// `ExecuteCommand.createRelationOperations` (1.20.1) : `vehicle` et
/// `controller` sont portées par `Entity`, les autres dépendent d'interfaces
/// que le joueur local n'implémente pas dans ce moteur (cf. `resolve_relation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Vehicle,
    Attacker,
    Controller,
    Leasher,
    Target,
    Origin,
    Passengers,
    Owner,
}

/// Entité représentable comme source d'exécution.
///
/// Le moteur n'a pas d'identité d'entité générique : les entités adressables
/// par commande sont le joueur local, les mobs vivants (`App::mobs`) et les
/// véhicules (`Boat`/`Minecart`/cheval). Un wagonnet n'expose pas de lacet
/// (`entity_pose` le refuse pour `at`/`facing`).
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEntity {
    /// Joueur local, avec son pseudo (`CommandSourceStack.getTextName`).
    Player(String),
    /// Véhicule (`Player.vehicle` ou sélection directe d'un bateau/wagonnet).
    Vehicle(crate::world::vehicle::VehicleRef),
    /// Mob vivant (`App::mobs`, index stable dans le vecteur).
    Mob {
        index: usize,
        kind: crate::entity::registry::MobKind,
    },
}

impl SourceEntity {
    pub fn is_player(&self) -> bool {
        matches!(self, SourceEntity::Player(_))
    }

    /// `Entity.getEyeHeight()` des entités représentables (1.20.1) :
    /// joueur 1.62 ; bateau = hauteur 0.5625 (`Boat.getEyeHeight`) ; wagonnet
    /// 0.7 × 0.85 (`Entity.getEyeHeight`, pas de surcharge) ; cheval
    /// 1.6 × 0.95 (`AbstractHorse.getStandingEyeHeight`).
    pub fn eye_height(&self) -> f64 {
        match self {
            SourceEntity::Player(_) => 1.62,
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Boat(_)) => 0.5625,
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Minecart(_)) => 0.595,
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Horse(_)) => 1.52,
            // `LivingEntity.getEyeHeight` ≈ 85 % de la hauteur (Player 1.62
            // excepté, traité ci-dessus). Approximation sans accès à `App`.
            SourceEntity::Mob { kind, .. } => f64::from(kind.height()) * 0.85,
        }
    }
}

/// Source d'exécution effective (`CommandSourceStack` réduit).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandSource {
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Ancre active : `true` = yeux (`getAnchorPosition` ajoute 1.62).
    pub eyes: bool,
    /// Entité source (`CommandSourceStack.entity`) ; joueur ou véhicule.
    pub entity: Option<SourceEntity>,
    /// Niveau de la source (`CommandSourceStack.level`).
    ///
    /// Le moteur ne charge qu'une dimension à la fois : `positioned in` ne peut
    /// pas basculer vers un autre niveau (cf. `resolve_source`).
    pub dimension: crate::world::gen::dimension::Dimension,
}

impl CommandSource {
    /// `CommandSourceStack.getAnchorPosition()` : position des yeux ou des
    /// pieds (`Player.getEyeHeight()` = 1.62 en 1.20.1).
    pub fn anchor_position(&self) -> [f64; 3] {
        if self.eyes {
            // `EntityAnchorArgument.Anchor.apply(CommandSourceStack)` : sans
            // entité, les yeux valent la position de la source.
            let eye = self.entity.as_ref().map_or(0.0, |e| e.eye_height());
            [self.position[0], self.position[1] + eye, self.position[2]]
        } else {
            self.position
        }
    }
}

/// Contexte de commande : arguments parsés + retour utilisateur.
#[derive(Clone)]
pub struct Context {
    pub args: HashMap<String, ArgValue>,
    /// Messages de retour `sendSuccess` (soumis à `sendCommandFeedback`).
    pub feedback: Vec<Vec<TextSegment>>,
    /// Messages `sendSystemMessage` directs (`/say`, `/me`, `/msg`,
    /// `/tellraw`), non filtrés par `sendCommandFeedback` (Vanilla).
    pub system_feedback: Vec<Vec<TextSegment>>,
    /// Dernier nœud matché (indice dans l'arène).
    pub last_node: usize,
    /// Nom du dernier nœud matché (littéral ou argument).
    pub last_node_name: String,
    /// Chemin des nœuds matchés depuis la racine (`["gamerule", "keepInventory", "value"]`).
    pub path: Vec<String>,
    /// Nœuds matchés et leurs étendues (`CommandContextBuilder.getNodes`).
    pub nodes: Vec<ContextNode>,
    /// Commande exécutable rencontrée sur le chemin.
    pub command: Option<CommandFn>,
    /// Étendue du dernier token matché (`CommandContextBuilder.range`).
    pub range: Option<(usize, usize)>,
    /// Entrée complète (sans `/`).
    pub input: String,
    /// Chaîne `/execute` en cours (modificateurs de source, dans l'ordre).
    pub source_ops: Vec<SourceOp>,
    /// Conditions `/execute if|unless` à vérifier avant la commande finale.
    pub conditions: Vec<Condition>,
    /// Callbacks `/execute store` appliqués au résultat de la commande finale.
    pub stores: Vec<StoreKind>,
    /// Source effective, calculée par `CommandDispatcher::execute`.
    pub source: Option<CommandSource>,
    /// Source initiale imposée par l'appelant (clic `run_command` d'un
    /// panneau : `SignBlockEntity.createCommandSourceStack` remplace la pose
    /// du joueur par le centre du panneau et une rotation nulle) ; `None` =
    /// pose du joueur local.
    pub source_override: Option<CommandSource>,
    /// Nœud terminal de condition nue (`/execute if block …` sans `run`) :
    /// l'exécuteur rapporte lui-même le résultat, sans passer par la
    /// vérification silencieuse des conditions.
    pub bare_condition: bool,
}

impl Context {
    pub fn new(input: impl Into<String>) -> Self {
        Self {
            args: HashMap::new(),
            feedback: Vec::new(),
            system_feedback: Vec::new(),
            last_node: 0,
            last_node_name: String::new(),
            path: Vec::new(),
            nodes: Vec::new(),
            command: None,
            range: None,
            input: input.into(),
            source_ops: Vec::new(),
            conditions: Vec::new(),
            stores: Vec::new(),
            source: None,
            source_override: None,
            bare_condition: false,
        }
    }

    /// Coordonnées d'origine (`CommandSourceStack.getPosition` + ancre).
    pub fn source_position(&self) -> [f64; 3] {
        self.source
            .as_ref()
            .map(|s| s.anchor_position())
            .unwrap_or([0.0, 0.0, 0.0])
    }

    /// Rotation de la source (`getRotation`).
    pub fn source_rotation(&self) -> (f32, f32) {
        self.source
            .as_ref()
            .map(|s| (s.yaw, s.pitch))
            .unwrap_or((0.0, 0.0))
    }

    pub fn int(&self, name: &str) -> Option<i32> {
        match self.args.get(name) {
            Some(ArgValue::Int(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.args.get(name) {
            Some(ArgValue::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    /// Argument `Double` (`/playsound` : volume, pitch, minVolume).
    pub fn double(&self, name: &str) -> Option<f64> {
        match self.args.get(name) {
            Some(ArgValue::Double(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn word(&self, name: &str) -> Option<&str> {
        match self.args.get(name) {
            Some(ArgValue::Word(v)) | Some(ArgValue::Str(v)) | Some(ArgValue::Entity(v)) => Some(v),
            _ => None,
        }
    }

    /// Rotation `yaw pitch` (`/tp ... <rotation>`).
    pub fn rotation(
        &self,
        name: &str,
    ) -> Option<(crate::command::parser::Coord, crate::command::parser::Coord)> {
        match self.args.get(name) {
            Some(ArgValue::Rotation(y, p)) => Some((*y, *p)),
            _ => None,
        }
    }

    pub fn pos(&self, name: &str) -> Option<&Coordinates> {
        match self.args.get(name) {
            Some(ArgValue::Pos(v)) | Some(ArgValue::BlockPos(v)) => Some(v),
            _ => None,
        }
    }

    pub fn item(&self, name: &str) -> Option<&str> {
        match self.args.get(name) {
            Some(ArgValue::Item(v)) => Some(v),
            _ => None,
        }
    }

    /// Nom du bloc d'une entrée `BlockStateArgument` (sans `minecraft:`).
    pub fn block(&self, name: &str) -> Option<&str> {
        match self.args.get(name) {
            Some(ArgValue::Block(v)) => Some(&v.name),
            _ => None,
        }
    }

    /// Entrée de bloc complète (`BlockStateArgument` : bloc + états + NBT).
    pub fn block_input(&self, name: &str) -> Option<&super::block_predicate::BlockInput> {
        match self.args.get(name) {
            Some(ArgValue::Block(v)) => Some(v),
            _ => None,
        }
    }

    /// Prédicat de bloc (`BlockPredicateArgument`).
    pub fn block_predicate(&self, name: &str) -> Option<&super::block_predicate::BlockPredicate> {
        match self.args.get(name) {
            Some(ArgValue::BlockPredicate(v)) => Some(v),
            _ => None,
        }
    }

    pub fn gamemode(&self, name: &str) -> Option<GameMode> {
        match self.args.get(name) {
            Some(ArgValue::GameMode(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn time(&self, name: &str) -> Option<i32> {
        match self.args.get(name) {
            Some(ArgValue::Time(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn weather(&self, name: &str) -> Option<Weather> {
        match self.args.get(name) {
            Some(ArgValue::Weather(v)) => Some(*v),
            _ => None,
        }
    }

    /// Ajoute une ligne de retour `sendSuccess` (soumis à
    /// `sendCommandFeedback` à l'affichage).
    pub fn success(&mut self, segments: Vec<TextSegment>) {
        self.feedback.push(segments);
    }

    /// `CommandSourceStack.sendSystemMessage` direct (non filtré par
    /// `sendCommandFeedback`, seulement par `silent`).
    pub fn system(&mut self, segments: Vec<TextSegment>) {
        self.system_feedback.push(segments);
    }
}

/// Nature d'un nœud.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    Root,
    Literal,
    Argument(ArgumentType),
}

/// Un nœud de l'arbre de commandes.
#[derive(Clone)]
pub struct CommandNode {
    pub name: String,
    pub kind: NodeKind,
    pub children: Vec<usize>,
    pub executes: Option<CommandFn>,
    /// Cible de la redirection Brigadier (`redirect`) : la suite de la ligne
    /// est parsée depuis ce nœud (les modificateurs `/execute` reviennent au
    /// nœud `execute`, `run` revient à la racine).
    pub redirect: Option<usize>,
    /// Action appliquée au contexte lors de la redirection (modificateur).
    pub redirect_action: Option<RedirectAction>,
    /// Nœud terminal d'une condition nue (`/execute if …` sans `run`).
    pub condition_report: bool,
}

/// Action de redirection (`RedirectModifier`) : enrichit le contexte avec une
/// opération de source, une condition ou un `store`. L'évaluation (monde,
/// scoreboard) a lieu à l'exécution, comme Vanilla.
pub type RedirectAction = fn(&mut Context);

/// Résultat de `parse` (`ParseResults`).
#[derive(Clone)]
pub struct ParseResults {
    pub input: String,
    /// Curseur final (fin du dernier token matché, ou début du niveau fautif).
    pub cursor: usize,
    /// Exceptions des enfants tentés à ce niveau (`getExceptions`).
    pub errors: Vec<CommandSyntaxException>,
    pub context: Context,
}

impl ParseResults {
    /// Vrai si rien n'a matché (`getContext().getRange().isEmpty()`).
    pub fn range_empty(&self) -> bool {
        self.context.range.is_none()
    }
}

/// Suggestions du Tab avec l'intervalle remplacé (`Suggestions` de Brigadier :
/// `getRange()` = `start..end`, `getList()` = `candidates`).
#[derive(Clone, Debug, PartialEq)]
pub struct TabCompletion {
    /// Début de l'intervalle remplacé (`Suggestions.getRange().getStart()`),
    /// `/` initial compris.
    pub start: usize,
    /// Fin de l'intervalle remplacé (`Suggestions.getRange().getEnd()`).
    pub end: usize,
    /// Candidats triés (`Suggestions.getList()`).
    pub candidates: Vec<String>,
}

impl TabCompletion {
    /// Intervalle remplacé `(start, end)`.
    pub fn range(&self) -> (usize, usize) {
        (self.start, self.end)
    }

    /// Plus long préfixe commun des candidats (`Strings.commonPrefix`).
    pub fn common_prefix(&self) -> String {
        let Some(first) = self.candidates.first() else {
            return String::new();
        };
        let mut end = first.len();
        for other in &self.candidates[1..] {
            end = end.min(other.len());
            let (a, b) = (first.as_bytes(), other.as_bytes());
            let mut i = 0;
            while i < end && a[i] == b[i] {
                i += 1;
            }
            end = i;
        }
        while end > 0 && !first.is_char_boundary(end) {
            end -= 1;
        }
        first[..end].to_string()
    }

    /// Remplace l'intervalle `[start, end]` de `input` par `replacement`
    /// (`Suggestion.apply`).
    pub fn replace(&self, input: &str, replacement: &str) -> String {
        let start = floor_boundary(input, self.start.min(input.len()));
        let mut out = input[..start].to_string();
        out.push_str(replacement);
        out
    }

    /// Applique le préfixe commun (`ChatScreen` : premier appui Tab).
    pub fn apply_common_prefix(&self, input: &str) -> String {
        self.replace(input, &self.common_prefix())
    }

    /// Applique le candidat `index` (cycle du client Vanilla).
    pub fn apply_candidate(&self, input: &str, index: usize) -> Option<String> {
        let candidate = self.candidates.get(index)?;
        Some(self.replace(input, candidate))
    }
}

/// État de complétion Tab du client Vanilla (`SuggestionWindow`) : le premier
/// Tab complète au plus long préfixe commun, les suivants **bouclent** sur les
/// candidats en conservant l'intervalle remplacé.
///
/// L'UI existante (`chat_tab_complete`) garde `CommandDispatcher::suggestions`,
/// qui reste idempotent ; ce type expose le cycle Vanilla pour les appelants
/// qui conservent l'état entre deux Tab (`TabCompleter::tab`).
#[derive(Clone, Debug, Default)]
pub struct TabCompleter {
    state: Option<TabState>,
}

#[derive(Clone, Debug)]
struct TabState {
    /// Entrée laissée par le Tab précédent (préfixe + candidat éventuel).
    input: String,
    completion: TabCompletion,
    /// Candidat en cours (`None` = seul le préfixe commun a été appliqué).
    index: Option<usize>,
}

impl TabCompleter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Oublie l'état courant (nouvelle saisie utilisateur).
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// Prochain appui Tab : renvoie `(nouvelle entrée, complétion du moment)`.
    ///
    /// - complétion vide : l'entrée est inchangée ;
    /// - premier Tab : préfixe commun des candidats ;
    /// - Tab successifs (entrée inchangée depuis le dernier Tab) : candidat
    ///   suivant, en boucle.
    pub fn tab(
        &mut self,
        dispatcher: &CommandDispatcher,
        input: &str,
        ctx: &SuggestionCtx,
    ) -> (String, TabCompletion) {
        if let Some(state) = &self.state {
            if state.input == input && !state.completion.candidates.is_empty() {
                let index = match state.index {
                    None => 0,
                    Some(i) => (i + 1) % state.completion.candidates.len(),
                };
                if let Some(applied) = state.completion.apply_candidate(input, index) {
                    let completion = state.completion.clone();
                    self.state = Some(TabState {
                        input: applied.clone(),
                        completion: completion.clone(),
                        index: Some(index),
                    });
                    return (applied, completion);
                }
            }
        }
        let completion = dispatcher.completions(input, ctx);
        if completion.candidates.is_empty() {
            // Aucun candidat : l'entrée reste telle quelle.
            self.state = None;
            return (input.to_string(), completion);
        }
        let applied = completion.apply_common_prefix(input);
        self.state = Some(TabState {
            input: applied.clone(),
            completion: completion.clone(),
            index: None,
        });
        (applied, completion)
    }
}

/// Arbre de commandes.
#[derive(Clone)]
pub struct CommandDispatcher {
    nodes: Vec<CommandNode>,
    root: usize,
}

impl Default for CommandDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandDispatcher {
    pub fn new() -> Self {
        Self {
            nodes: vec![CommandNode {
                name: String::new(),
                kind: NodeKind::Root,
                children: Vec::new(),
                executes: None,
                redirect: None,
                redirect_action: None,
                condition_report: false,
            }],
            root: 0,
        }
    }

    pub fn root(&self) -> usize {
        self.root
    }

    pub fn node_name(&self, node: usize) -> &str {
        &self.nodes[node].name
    }

    pub fn node_kind(&self, node: usize) -> NodeKind {
        self.nodes[node].kind
    }

    /// Enregistre un littéral sous `parent` (créé s'il n'existe pas déjà).
    pub fn literal(&mut self, parent: usize, name: &str) -> usize {
        if let Some(&existing) = self.nodes[parent]
            .children
            .iter()
            .find(|&&c| self.nodes[c].kind == NodeKind::Literal && self.nodes[c].name == name)
        {
            return existing;
        }
        let idx = self.nodes.len();
        self.nodes.push(CommandNode {
            name: name.to_string(),
            kind: NodeKind::Literal,
            children: Vec::new(),
            executes: None,
            redirect: None,
            redirect_action: None,
            condition_report: false,
        });
        self.nodes[parent].children.push(idx);
        idx
    }

    /// Enregistre un argument sous `parent`.
    pub fn argument(&mut self, parent: usize, name: &str, ty: ArgumentType) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(CommandNode {
            name: name.to_string(),
            kind: NodeKind::Argument(ty),
            children: Vec::new(),
            executes: None,
            redirect: None,
            redirect_action: None,
            condition_report: false,
        });
        self.nodes[parent].children.push(idx);
        idx
    }

    /// Attache une exécution à un nœud (`executes`).
    pub fn executes(&mut self, node: usize, f: CommandFn) {
        self.nodes[node].executes = Some(f);
    }

    /// Exécution terminale d'une condition nue (`/execute if …`).
    pub fn condition_executes(&mut self, node: usize, f: CommandFn) {
        self.nodes[node].executes = Some(f);
        self.nodes[node].condition_report = true;
    }

    /// Redirige la suite de la ligne vers `target` (`redirect` Brigadier).
    pub fn redirect(&mut self, node: usize, target: usize) {
        self.nodes[node].redirect = Some(target);
    }

    /// Redirection avec `RedirectModifier` (`fork`/`redirect` Vanilla).
    pub fn redirect_with(&mut self, node: usize, target: usize, action: RedirectAction) {
        self.nodes[node].redirect = Some(target);
        self.nodes[node].redirect_action = Some(action);
    }

    /// `CommandDispatcher.parse` : ne peut pas échouer, collecte les erreurs.
    pub fn parse(&self, input: &str) -> ParseResults {
        let reader = StringReader::new(input);
        let ctx = Context::new(input);
        self.parse_nodes(self.root, &reader, &ctx)
    }

    fn parse_nodes(&self, node: usize, reader: &StringReader, ctx: &Context) -> ParseResults {
        let cursor = reader.cursor();
        let mut errors: Vec<CommandSyntaxException> = Vec::new();
        let mut potentials: Vec<ParseResults> = Vec::new();

        for &child in &self.nodes[node].children {
            let mut creader = reader.clone();
            let mut cctx = ctx.clone();
            let start = creader.cursor();

            let parsed: Result<(), CommandSyntaxException> = match self.nodes[child].kind {
                NodeKind::Root => Ok(()),
                NodeKind::Literal => {
                    // `LiteralCommandNode.parse` (Brigadier) : compare le
                    // littéral **brut** au curseur (pas seulement les
                    // caractères de `readUnquotedString` : les littéraux `*`,
                    // `=`, `<=`… sont valides) puis exige un espace ou la fin
                    // de l'entrée ; le curseur avance de la longueur exacte.
                    let literal = &self.nodes[child].name;
                    let input = creader.input();
                    let end = start + literal.len();
                    let matched = end <= input.len()
                        && input.is_char_boundary(end)
                        && &input[start..end] == literal.as_str()
                        && (end == input.len() || input.as_bytes()[end] == b' ');
                    if matched {
                        creader.set_cursor(end);
                        Ok(())
                    } else {
                        creader.set_cursor(start);
                        let message = tr("argument.literal.incorrect", "Expected literal %s")
                            .replacen("%s", literal, 1);
                        Err(CommandSyntaxException::at(message, creader.input(), start))
                    }
                }
                NodeKind::Argument(ty) => ty.parse(&mut creader).map(|v| {
                    cctx.args.insert(self.nodes[child].name.clone(), v);
                }),
            };

            if let Err(e) = parsed {
                errors.push(e);
                continue;
            }

            // `parseNodes` : le token doit être suivi d'un espace.
            if creader.can_read() && creader.peek() != Some(' ') {
                errors.push(CommandSyntaxException::from_reader(
                    tr(
                        "command.expected.separator",
                        "Expected whitespace to end one argument, but found trailing data",
                    ),
                    &creader,
                ));
                continue;
            }

            cctx.range = Some((start, creader.cursor()));
            cctx.last_node = child;
            cctx.last_node_name = self.nodes[child].name.clone();
            cctx.path.push(self.nodes[child].name.clone());
            cctx.nodes.push(ContextNode {
                node: child,
                name: self.nodes[child].name.clone(),
                start,
                end: creader.cursor(),
            });
            if let Some(f) = self.nodes[child].executes {
                cctx.command = Some(f);
            }
            if let Some(action) = self.nodes[child].redirect_action {
                action(&mut cctx);
            }
            // `redirect` : la suite est parsée depuis la cible, avec le
            // contexte enrichi par l'action (source/condition/store).
            let next = self.nodes[child].redirect.unwrap_or(child);
            if creader.can_read_at(2) {
                creader.skip(); // un seul espace (séparateur Vanilla)
                potentials.push(self.parse_nodes(next, &creader, &cctx));
            } else {
                if self.nodes[child].condition_report {
                    cctx.bare_condition = true;
                }
                potentials.push(ParseResults {
                    input: cctx.input.clone(),
                    cursor: creader.cursor(),
                    errors: Vec::new(),
                    context: cctx,
                });
            }
        }

        if !potentials.is_empty() {
            // `parseNodes` : un parse complet l'emporte, puis un potentiel sans
            // exception ; à égalité, l'ordre d'enregistrement (tri stable).
            potentials.sort_by(|a, b| {
                let a_done = a.cursor >= a.input.len();
                let b_done = b.cursor >= b.input.len();
                match (a_done, b_done) {
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    _ => match (a.errors.is_empty(), b.errors.is_empty()) {
                        (true, false) => Ordering::Less,
                        (false, true) => Ordering::Greater,
                        _ => Ordering::Equal,
                    },
                }
            });
            return potentials.remove(0);
        }

        ParseResults {
            input: ctx.input.clone(),
            cursor,
            errors,
            context: ctx.clone(),
        }
    }

    /// `CommandDispatcher.execute(ParseResults)` : applique la règle de fusion
    /// des erreurs Vanilla puis exécute le nœud terminal.
    pub fn execute(
        &self,
        app: &mut crate::App,
        parse: &mut ParseResults,
    ) -> Result<i32, CommandSyntaxException> {
        if parse.cursor < parse.input.len() {
            if parse.errors.len() == 1 {
                return Err(parse.errors[0].clone());
            }
            if parse.range_empty() {
                return Err(CommandSyntaxException::at(
                    tr(
                        "command.unknown.command",
                        "Unknown or incomplete command, see below for error",
                    ),
                    &parse.input,
                    parse.cursor,
                ));
            }
            return Err(CommandSyntaxException::at(
                tr("command.unknown.argument", "Incorrect argument for command"),
                &parse.input,
                parse.cursor,
            ));
        }
        // `/execute` : sources effectives (fork multi-entités), puis conditions
        // et commande exécutées pour chaque source retenue (Brigadier).
        let sources = if !parse.context.source_ops.is_empty() || parse.context.source.is_none()
        {
            resolve_sources(app, &parse.context)?
        } else {
            parse.context.source.clone().into_iter().collect()
        };
        if sources.is_empty() {
            return Ok(0);
        }
        // Conditions par source : une source dont la condition échoue est
        // écartée du fork (les autres continuent), `bare_condition` laisse le
        // nœud terminal rapporter lui-même le résultat.
        let mut active: Vec<CommandSource> = Vec::new();
        for source in sources {
            parse.context.source = Some(source.clone());
            if !parse.context.bare_condition {
                let mut pass = true;
                for condition in parse.context.conditions.clone() {
                    let holds = condition_eval(app, &parse.context, &condition.kind)?;
                    if holds == condition.negate {
                        pass = false;
                        break;
                    }
                }
                if !pass {
                    continue;
                }
            }
            active.push(source);
        }
        if active.is_empty() {
            return Ok(0);
        }
        // `ObjectiveArgument` résout l'objectif au parse : erreur avant toute
        // exécution (y compris pour un `store`). De même, `/execute store …
        // bossbar <id>` résout la barre via `BossBarCommands.getBossBar`.
        for store in &parse.context.stores {
            match store {
                StoreKind::Score { objective, .. } => objective_exists(app, objective)?,
                StoreKind::BossBar { id, .. } => {
                    let exists = match app.world.lock() {
                        Ok(world) => world.custom_bossbars.contains(id),
                        Err(_) => false,
                    };
                    if !exists {
                        return Err(super::commands::bossbar_unknown_error(id));
                    }
                }
                StoreKind::Data { .. } => {}
            }
        }
        let f = match parse.context.command {
            Some(f) => f,
            None => {
                return Err(CommandSyntaxException::at(
                    tr(
                        "command.unknown.command",
                        "Unknown or incomplete command, see below for error",
                    ),
                    &parse.input,
                    parse.cursor,
                ))
            }
        };
        let stores = parse.context.stores.clone();
        let mut total: i32 = 0;
        for source in active {
            parse.context.source = Some(source);
            let result = f(app, &mut parse.context);
            // `ResultConsumer` (`ContextChain.runExecutable`) : les stores sont
            // appliqués dans les deux cas — échec ⇒ `(false, 0)`.
            let (count, success) = match &result {
                Ok(count) => (*count, true),
                Err(_) => (0, false),
            };
            for store in &stores {
                apply_store(app, &parse.context, store, count, success);
            }
            total = total.wrapping_add(result?);
        }
        Ok(total)
    }

    /// Marche dans l'arbre jusqu'au nœud le plus profond matché (pour le Tab
    /// et `/help <commande>`) : renvoie `(nœud, début du token partiel)`.
    pub fn walk(&self, input: &str) -> (usize, usize) {
        let mut reader = StringReader::new(input);
        let mut node = self.root;
        loop {
            reader.skip_whitespace();
            if !reader.can_read() {
                return (node, reader.cursor());
            }
            let cursor = reader.cursor();
            let mut matched: Option<(usize, StringReader)> = None;
            for &child in &self.nodes[node].children {
                let mut creader = reader.clone();
                let ok = match self.nodes[child].kind {
                    NodeKind::Root => false,
                    NodeKind::Literal => {
                        let literal = &self.nodes[child].name;
                        let is_operator =
                            literal.chars().all(|c| matches!(c, '=' | '<' | '>'));
                        if is_operator {
                            let input = creader.input();
                            let start = creader.cursor();
                            let ok = start + literal.len() <= input.len()
                                && input[start..start + literal.len()] == *literal
                                && (start + literal.len() == input.len()
                                    || input.as_bytes()[start + literal.len()] == b' ');
                            if ok {
                                creader.set_cursor(start + literal.len());
                            }
                            ok
                        } else {
                            creader.read_unquoted_string() == *literal
                        }
                    }
                    NodeKind::Argument(ty) => ty.parse(&mut creader).is_ok(),
                };
                if ok {
                    matched = Some((child, creader));
                    break;
                }
            }
            match matched {
                Some((child, creader)) => {
                    node = child;
                    reader = creader;
                }
                None => return (node, cursor),
            }
        }
    }

    // ── Suggestions du Tab ───────────────────────────────────────────────────

    /// `CommandContextBuilder.findSuggestionContext(cursor)` : nœud parent et
    /// début du token en cours de frappe, à partir du contexte de parse.
    ///
    /// - curseur après le dernier token (entrée finissant par un espace) :
    ///   parent = dernier nœud, début = fin du dernier token + 1 ;
    /// - curseur **dans** un token : parent = nœud précédent, début = début du
    ///   token (complétion en place du token courant) ;
    /// - sinon : parent = dernier nœud, début = début du contexte.
    fn find_suggestion_context(&self, parse: &ParseResults, cursor: usize) -> (usize, usize) {
        let nodes = &parse.context.nodes;
        let (range_start, range_end) = match (nodes.first(), nodes.last()) {
            (Some(first), Some(_)) => (
                first.start,
                nodes.iter().map(|n| n.end).max().unwrap_or(first.end),
            ),
            _ => parse.context.range.unwrap_or((0, 0)),
        };
        if range_start > cursor {
            return (self.root, 0);
        }
        if range_end < cursor {
            let Some(last) = nodes.last() else {
                return (self.root, range_start);
            };
            return (last.node, last.end + 1);
        }
        let mut previous = self.root;
        for context_node in nodes {
            if context_node.start <= cursor && cursor <= context_node.end {
                return (previous, context_node.start);
            }
            previous = context_node.node;
        }
        (previous, range_start)
    }

    /// `getCompletionSuggestions` : suggestions du nœud le plus profond matché
    /// pour l'entrée donnée, avec l'intervalle remplacé (`/` initial compris).
    pub fn completions(&self, input: &str, ctx: &SuggestionCtx) -> TabCompletion {
        let (command, offset) = match input.strip_prefix('/') {
            Some(rest) => (rest, 1),
            None => (input, 0),
        };
        let parse = self.parse(command);
        let cursor = command.len();
        let (parent, start) = self.find_suggestion_context(&parse, cursor);
        let start = floor_boundary(command, start.min(cursor));
        let partial = &command[start..];
        let mut candidates: Vec<String> = Vec::new();
        for &child in &self.nodes[parent].children {
            match self.nodes[child].kind {
                NodeKind::Root => {}
                NodeKind::Literal => {
                    // `LiteralCommandNode.listSuggestions` : préfixe insensible
                    // à la casse.
                    if self.nodes[child]
                        .name
                        .to_ascii_lowercase()
                        .starts_with(&partial.to_ascii_lowercase())
                    {
                        candidates.push(self.nodes[child].name.clone());
                    }
                }
                NodeKind::Argument(ty) => {
                    // `AdvancementCommands` : les suggestions du critère sont
                    // les critères **de l'advancement déjà choisi**
                    // (`getCriteria().keySet()`), pas une liste globale.
                    if self.nodes[child].name == "criterion" {
                        if let Some(ArgValue::Str(advancement)) =
                            parse.context.args.get("advancement")
                        {
                            let short = advancement
                                .strip_prefix("minecraft:")
                                .unwrap_or(advancement);
                            if let Some(def) = crate::minecraft_data::advancement_registry()
                                .get(short)
                            {
                                candidates.extend(
                                    def.criteria
                                        .iter()
                                        .filter(|c| matches_substr(partial, c))
                                        .cloned(),
                                );
                                continue;
                            }
                        }
                    }
                    // `BossBarCommands.SUGGEST_BOSS_BAR` : identifiants des
                    // barres personnalisées (`/bossbar … <id>` et
                    // `/execute store … bossbar <id>`).
                    if self.nodes[child].name == "id"
                        && parse.context.path.iter().any(|p| p == "bossbar")
                        && matches!(ty, ArgumentType::ResourceLocation)
                    {
                        candidates.extend(suggest_resources(&ctx.bossbars, partial, None));
                        continue;
                    }
                    // `DataPackCommand` : `UNSELECTED_PACKS` pour `enable
                    // <name>` et `SELECTED_PACKS` pour `disable <name>` /
                    // `after|before <existing>`.
                    if matches!(self.nodes[child].name.as_str(), "name" | "existing")
                        && parse.context.path.iter().any(|p| p == "datapack")
                        && matches!(ty, ArgumentType::String)
                    {
                        let existing = self.nodes[child].name == "existing"
                            || parse.context.path.iter().any(|p| p == "disable");
                        let list = if existing {
                            &ctx.datapacks_enabled
                        } else {
                            &ctx.datapacks_available
                        };
                        let filter = partial.trim_matches('"').to_ascii_lowercase();
                        for id in list {
                            if matches_substr(&filter, id) {
                                candidates.push(escape_string_argument(id));
                            }
                        }
                        continue;
                    }
                    // `ColorArgument.color` de `/team modify <team> color` :
                    // les 16 couleurs `ChatFormatting` (`getNames(true, false)`).
                    if self.nodes[parent].name == "color"
                        && parse.context.path.iter().any(|p| p == "team")
                        && matches!(ty, ArgumentType::Word)
                    {
                        let p = partial.to_ascii_lowercase();
                        candidates.extend(
                            crate::world::scoreboard::COLOR_NAMES
                                .iter()
                                .filter(|name| name.starts_with(&p))
                                .map(|name| (*name).to_string()),
                        );
                        continue;
                    }
                    candidates.extend(self.argument_suggestions(ty, partial, ctx))
                }
            }
        }
        // `SuggestionsBuilder.suggest` : le texte identique au restant est ignoré.
        candidates.retain(|c| c != partial);
        candidates.sort();
        candidates.dedup();
        TabCompletion {
            start: offset + start,
            end: input.len(),
            candidates,
        }
    }

    /// `getCompletionSuggestions` simplifié : `(index de départ, candidats)`.
    ///
    /// L'index inclut le `/` éventuel de l'entrée d'origine. Pour le cycle du
    /// client Vanilla (Tab successifs), voir [`TabCompleter`].
    pub fn suggestions(&self, input: &str, ctx: &SuggestionCtx) -> (usize, Vec<String>) {
        let completion = self.completions(input, ctx);
        (completion.start, completion.candidates)
    }

    /// `ArgumentType.listSuggestions` + fournisseurs Vanilla du moteur.
    fn argument_suggestions(
        &self,
        ty: ArgumentType,
        partial: &str,
        ctx: &SuggestionCtx,
    ) -> Vec<String> {
        match ty {
            // `Vec3Argument` / `BlockPosArgument` : `^` → repère local,
            // sinon coordonnées absolues de la source (`~` en continuation).
            ArgumentType::Pos => suggest_coordinates(partial, ctx.player_pos, false),
            ArgumentType::BlockPos => suggest_coordinates(partial, ctx.player_pos, true),
            // `ElementSuggestionType.ALL` : éléments + tags `#minecraft:…`.
            ArgumentType::Item => {
                suggest_resources(&item_names(), partial, Some(&item_tag_names()))
            }
            ArgumentType::Block => {
                suggest_resources(&block_names(), partial, Some(&block_tag_names()))
            }
            ArgumentType::EntitySummon => suggest_resources(&summon_names(), partial, None),
            ArgumentType::GameMode => {
                let mut out = ty.suggestions(partial, ctx);
                // Alias historiques (`s`/`c`/`a`/`sp`) acceptés par le parseur du
                // moteur, proposés en complément dès qu'un préfixe est saisi.
                if !partial.is_empty() {
                    let prefix = partial.to_ascii_lowercase();
                    for (alias, _) in GameMode::aliases() {
                        if alias.starts_with(&prefix) {
                            out.push(alias.to_string());
                        }
                    }
                }
                out
            }
            other => other.suggestions(partial, ctx),
        }
    }

    fn usage_text(&self, node: usize) -> String {
        match self.nodes[node].kind {
            NodeKind::Root => String::new(),
            NodeKind::Literal => self.nodes[node].name.clone(),
            NodeKind::Argument(_) => format!("<{}>", self.nodes[node].name),
        }
    }

    /// `getSmartUsage` : usages compressés (`[optionnel]`, `(a|b)`).
    pub fn smart_usage(&self, node: usize) -> Vec<String> {
        let optional = self.nodes[node].executes.is_some();
        self.nodes[node]
            .children
            .iter()
            .map(|&child| self.smart_usage_child(child, optional, false))
            .collect()
    }

    fn smart_usage_child(&self, node: usize, optional: bool, deep: bool) -> String {
        let self_text = if optional {
            format!("[{}]", self.usage_text(node))
        } else {
            self.usage_text(node)
        };
        let child_optional = self.nodes[node].executes.is_some();
        if !deep {
            let children = &self.nodes[node].children;
            if children.len() == 1 {
                let usage = self.smart_usage_child(children[0], child_optional, child_optional);
                return format!("{} {}", self_text, usage);
            } else if children.len() > 1 {
                // `getSmartUsage` : si tous les enfants partagent le même usage,
                // il est compressé en une seule branche.
                let usages: Vec<String> = children
                    .iter()
                    .map(|&c| self.smart_usage_child(c, child_optional, true))
                    .collect();
                let first = &usages[0];
                if usages.iter().all(|u| u == first) {
                    let wrapped = if child_optional {
                        format!("[{}]", first)
                    } else {
                        first.clone()
                    };
                    return format!("{} {}", self_text, wrapped);
                }
                let (open, close) = if child_optional {
                    ("[", "]")
                } else {
                    ("(", ")")
                };
                let joined = children
                    .iter()
                    .map(|&c| self.usage_text(c))
                    .collect::<Vec<_>>()
                    .join("|");
                return format!("{} {}{}{}", self_text, open, joined, close);
            }
        }
        self_text
    }
}

// ── Fournisseurs de suggestions (registres du moteur) ────────────────────────

/// Nombre maximal d'identifiants d'items parcourus (comme `types::item_names`).
const ITEM_SCAN_MAX: u32 = 4096;

/// Noms d'items (`minecraft:<nom>`, triés).
fn item_names() -> Vec<String> {
    let mut out = Vec::new();
    for id in 0..ITEM_SCAN_MAX {
        if let Some(name) = crate::minecraft_data::item_name_by_id(id) {
            out.push(format!("minecraft:{}", name));
        }
    }
    out.sort();
    out
}

/// Noms de blocs (`minecraft:<nom>`, triés).
fn block_names() -> Vec<String> {
    let mut out = Vec::new();
    for id in 0..crate::minecraft_data::block_count() {
        let name = crate::minecraft_data::block_name(id as u16);
        if name != "unknown" {
            out.push(format!("minecraft:{}", name));
        }
    }
    out.sort();
    out
}

/// Entités invoquables (`/summon`) : extension `item` + mobs implémentés.
fn summon_names() -> Vec<String> {
    let mut out = vec!["minecraft:item".to_string()];
    out.extend(
        crate::entity::registry::MobKind::ALL
            .iter()
            .map(|k| k.name().to_string()),
    );
    out.sort();
    out.dedup();
    out
}

/// Noms des tags d'items (`planks`, `logs`… — `item_tags.json`), triés.
fn item_tag_names() -> Vec<String> {
    let mut out: Vec<String> = crate::minecraft_data::registry()
        .tags
        .iter()
        .map(|t| t.name.clone())
        .collect();
    out.sort();
    out
}

/// Tags utilisables pour un argument `block` : les données du moteur
/// n'exposent que les tags d'items, on ne garde donc que ceux dont **tous** les
/// items ont un bloc homonyme (`planks`, `logs`, `wool`… ; `arrows` est écarté).
pub(super) fn block_tag_names() -> Vec<String> {
    let mut out: Vec<String> = crate::minecraft_data::registry()
        .tags
        .iter()
        .filter(|tag| {
            !tag.items.is_empty()
                && tag.items.iter().all(|&id| {
                    crate::minecraft_data::item_name_by_id(id)
                        .map(|name| crate::minecraft_data::id_by_name(name).is_some())
                        .unwrap_or(false)
                })
        })
        .map(|t| t.name.clone())
        .collect();
    out.sort();
    out
}

/// `SharedSuggestionProvider.filterResources` : restant sans `:` → namespace
/// ou (si `minecraft`) chemin ; avec `:` → nom complet. `matchesSubStr` fait le
/// reste (segments `_`).
/// `StringArgumentType.escapeIfRequired` : entoure de guillemets (avec
/// échappements `\\`/`\"`) si la chaîne contient un caractère hors
/// `[0-9A-Za-z_.+-]` (ex. `file/Pack`).
fn escape_string_argument(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
    if plain {
        text.to_string()
    } else {
        format!(
            "\"{}\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

fn suggest_resources(elements: &[String], partial: &str, tags: Option<&[String]>) -> Vec<String> {
    let remaining = partial.to_ascii_lowercase();
    let mut out = Vec::new();
    if let Some(names) = tags {
        if let Some(tag_prefix) = tag_filter_prefix(&remaining) {
            for name in names {
                if matches_substr(&tag_prefix, name) {
                    out.push(format!("#{}:{}", ResourceLocation::DEFAULT_NAMESPACE, name));
                }
            }
        }
    }
    for element in elements {
        let name = element.to_ascii_lowercase();
        let selected = if remaining.contains(':') {
            matches_substr(&remaining, &name)
        } else {
            let (namespace, path) = name
                .as_str()
                .split_once(':')
                .unwrap_or((ResourceLocation::DEFAULT_NAMESPACE, name.as_str()));
            matches_substr(&remaining, namespace)
                || (namespace == ResourceLocation::DEFAULT_NAMESPACE
                    && matches_substr(&remaining, path))
        };
        if selected {
            out.push(element.clone());
        }
    }
    out
}

/// Préfixe de tag exploitable (`#minecraft:planks` → `planks`) : les tags ne
/// sont proposés que pour un restant vide ou commençant par `#` (Vanilla
/// `filterResources(tags, remaining, "#")`), et la syntaxe est validée par
/// [`StringReader::read_resource_or_tag`] (namespace `minecraft` uniquement,
/// seuls tags des données).
fn tag_filter_prefix(remaining: &str) -> Option<String> {
    if remaining.is_empty() {
        return Some(String::new());
    }
    let body = remaining.strip_prefix('#')?;
    if body.is_empty() {
        return Some(String::new());
    }
    let mut reader = StringReader::new(remaining);
    match reader.read_resource_or_tag() {
        Ok(ResourceOrTag::Tag(location))
            if !reader.can_read() && location.namespace == ResourceLocation::DEFAULT_NAMESPACE =>
        {
            Some(location.path)
        }
        _ => None,
    }
}

/// `SharedSuggestionProvider.suggestCoordinates` : construit la suite complète
/// (`x y z`) puis ses préfixes, en validant la chaîne entière
/// (`Commands.createValidator`) ; `^` bascule sur le repère local.
fn suggest_coordinates(partial: &str, pos: [f64; 3], block_positions: bool) -> Vec<String> {
    let validate = |candidate: &str| -> bool {
        let mut reader = StringReader::new(candidate);
        let parsed = if block_positions {
            reader.read_block_pos()
        } else {
            reader.read_vec3()
        };
        parsed.is_ok() && !reader.can_read()
    };
    let (x, y, z) = if partial.starts_with('^') {
        // `LocalCoordinates.DEFAULT_LOCAL` : `^ ^ ^`.
        ("^".to_string(), "^".to_string(), "^".to_string())
    } else if block_positions {
        (
            (pos[0].floor() as i64).to_string(),
            (pos[1].floor() as i64).to_string(),
            (pos[2].floor() as i64).to_string(),
        )
    } else {
        // `%.2f` (`ClientSuggestionProvider.formatDouble`).
        (
            format!("{:.2}", pos[0]),
            format!("{:.2}", pos[1]),
            format!("{:.2}", pos[2]),
        )
    };
    let mut list = Vec::new();
    if partial.is_empty() {
        let full = format!("{} {} {}", x, y, z);
        if validate(&full) {
            list.push(x.clone());
            list.push(format!("{} {}", x, y));
            list.push(full);
        }
    } else {
        let parts: Vec<&str> = partial.split(' ').collect();
        if parts.len() == 1 {
            let full = format!("{} {} {}", parts[0], y, z);
            if validate(&full) {
                list.push(format!("{} {}", parts[0], y));
                list.push(full);
            }
        } else if parts.len() == 2 {
            let full = format!("{} {} {}", parts[0], parts[1], z);
            if validate(&full) {
                list.push(full);
            }
        }
    }
    // `SharedSuggestionProvider.suggest` : filtre `matchesSubStr(restant, …)`.
    list.retain(|c| matches_substr(partial, c));
    list
}

// ────────────────── `/execute` : source, conditions, stores ──────────────────

/// `ResourceLocation.read` : un identifiant sans `:` prend le namespace
/// `minecraft` (déjà appliqué par `ArgumentType::Dimension`, ceinture ici).
fn normalize_dimension(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_string()
    } else {
        format!("minecraft:{raw}")
    }
}

// ───────────────────── Sélecteurs d'entités (`EntitySelector`) ───────────────
//
// Modèle d'entités adressables par commande : joueur local, mobs vivants
// (`App::mobs`), bateaux et wagonnets (`App::worlds`). Les sélecteurs portent
// `@s`, `@p`, `@a`, `@r`, `@e` et un sous-ensemble d'options (`type`, `limit`,
// `sort`, `distance`, `x/y/z/dx/dy/dz`, `name`, `gamemode`, `level`, `tag`) ;
// une option inconnue est refusée explicitement. Les sélections multiples
// alimentent les `fork` `/execute` (une source par entité, comme Brigadier).

/// Entité adressable par une commande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandEntity {
    Player,
    Mob(usize),
    Boat(usize),
    Minecart(usize),
}

impl CommandEntity {
    /// Conversion depuis une entité source `/execute`.
    pub fn from_source(entity: &SourceEntity) -> Self {
        match entity {
            SourceEntity::Player(_) => CommandEntity::Player,
            SourceEntity::Mob { index, .. } => CommandEntity::Mob(*index),
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Boat(i)) => {
                CommandEntity::Boat(*i)
            }
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Minecart(i)) => {
                CommandEntity::Minecart(*i)
            }
            SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Horse(i)) => {
                CommandEntity::Mob(*i)
            }
        }
    }

    /// Conversion vers une entité source `/execute` (si elle existe encore).
    pub fn to_source(&self, app: &crate::App) -> Option<SourceEntity> {
        match self {
            CommandEntity::Player => app
                .player
                .as_ref()
                .map(|_| SourceEntity::Player(app.player_name.clone())),
            CommandEntity::Mob(index) => app.mobs.get(*index).map(|mob| SourceEntity::Mob {
                index: *index,
                kind: mob.kind,
            }),
            CommandEntity::Boat(index) => app
                .worlds
                .boats
                .get(*index)
                .map(|_| SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Boat(*index))),
            CommandEntity::Minecart(index) => app
                .worlds
                .minecarts
                .get(*index)
                .map(|_| {
                    SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Minecart(*index))
                }),
        }
    }
}

/// Nom d'affichage Vanilla (`Entity.getDisplayName`) d'une entité adressable.
pub fn command_entity_display_name(app: &crate::App, entity: &CommandEntity) -> String {
    match entity {
        CommandEntity::Player => app.player_name.clone(),
        CommandEntity::Mob(index) => app
            .mobs
            .get(*index)
            .map(|mob| mob.kind.display_name())
            .unwrap_or_else(|| "Unknown".to_string()),
        CommandEntity::Boat(index) => {
            let Some(boat) = app.worlds.boats.get(*index) else {
                return "Unknown".to_string();
            };
            let mut name = boat.kind.item_name().to_string();
            if boat.chest {
                name = if let Some(stem) = name.strip_suffix("_raft") {
                    format!("{stem}_chest_raft")
                } else if let Some(stem) = name.strip_suffix("_boat") {
                    format!("{stem}_chest_boat")
                } else {
                    format!("chest_{name}")
                };
            }
            let key = format!("item.minecraft.{name}");
            let translated = crate::minecraft_data::lang(&key);
            if translated.is_empty() {
                name
            } else {
                translated.to_string()
            }
        }
        CommandEntity::Minecart(index) => {
            let Some(cart) = app.worlds.minecarts.get(*index) else {
                return "Unknown".to_string();
            };
            let entity_name = cart.kind.entity_name();
            let key = format!("entity.minecraft.{entity_name}");
            let translated = crate::minecraft_data::lang(&key);
            if translated.is_empty() {
                entity_name.to_string()
            } else {
                translated.to_string()
            }
        }
    }
}

/// Position (pieds) d'une entité adressable.
pub fn command_entity_position(app: &crate::App, entity: &CommandEntity) -> Option<[f64; 3]> {
    match entity {
        CommandEntity::Player => app.player.as_ref().map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        }),
        CommandEntity::Mob(index) => app.mobs.get(*index).map(|mob| {
            [
                mob.position.x as f64,
                mob.position.y as f64,
                mob.position.z as f64,
            ]
        }),
        CommandEntity::Boat(index) => app.worlds.boats.get(*index).map(|boat| {
            [
                boat.position.x as f64,
                boat.position.y as f64,
                boat.position.z as f64,
            ]
        }),
        CommandEntity::Minecart(index) => app.worlds.minecarts.get(*index).map(|cart| {
            [
                cart.position.x as f64,
                cart.position.y as f64,
                cart.position.z as f64,
            ]
        }),
    }
}

/// Types Vanilla (`EntityType` id) d'une entité adressable, sans namespace.
fn command_entity_type_names(app: &crate::App, entity: &CommandEntity) -> Vec<String> {
    match entity {
        CommandEntity::Player => vec!["player".to_string()],
        CommandEntity::Mob(index) => app
            .mobs
            .get(*index)
            .map(|mob| vec![mob.kind.path().to_string()])
            .unwrap_or_default(),
        CommandEntity::Boat(index) => match app.worlds.boats.get(*index) {
            Some(boat) => {
                let mut names = vec![if boat.chest {
                    "chest_boat".to_string()
                } else {
                    "boat".to_string()
                }];
                // Variante d'item (`oak_boat`, `bamboo_raft`…) acceptée en
                // plus du type d'entité générique dans les sélecteurs.
                names.push(boat.kind.item_name().to_string());
                names
            }
            None => Vec::new(),
        },
        CommandEntity::Minecart(index) => app
            .worlds
            .minecarts
            .get(*index)
            .map(|cart| vec![cart.kind.entity_name().to_string()])
            .unwrap_or_default(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectorSort {
    Arbitrary,
    Nearest,
    Furthest,
    Random,
}

#[derive(Clone, Debug, Default)]
struct SelectorOptions {
    limit: Option<usize>,
    sort: Option<SelectorSort>,
    type_filter: Option<(bool, String)>,
    name_filter: Option<(bool, String)>,
    gamemode: Option<GameMode>,
    level: Option<i32>,
    tag_filter: Option<(bool, String)>,
    distance: Option<(Option<f64>, Option<f64>)>,
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
    dx: Option<f64>,
    dy: Option<f64>,
    dz: Option<f64>,
}

fn selector_tr(key: &str, fallback: &'static str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

fn selector_error(key: &str, fallback: &'static str, arg: Option<&str>) -> CommandSyntaxException {
    let mut message = selector_tr(key, fallback);
    if let Some(arg) = arg {
        message = message.replacen("%s", arg, 1);
    }
    CommandSyntaxException::simple(message)
}

fn split_selector_options(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in text.chars() {
        if let Some(q) = quote {
            current.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                current.push(c);
            }
            ',' => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    parts.push(current);
    parts
}

fn selector_unquote(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        if (bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'')
        {
            let inner = &trimmed[1..trimmed.len() - 1];
            let mut out = String::new();
            let mut escaped = false;
            for c in inner.chars() {
                if escaped {
                    out.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else {
                    out.push(c);
                }
            }
            return out;
        }
    }
    trimmed.to_string()
}

fn parse_selector_range(
    raw: &str,
    allow_negative: bool,
) -> Option<(Option<f64>, Option<f64>)> {
    if let Some((a, b)) = raw.split_once("..") {
        let min = if a.is_empty() {
            None
        } else {
            Some(a.parse::<f64>().ok()?)
        };
        let max = if b.is_empty() {
            None
        } else {
            Some(b.parse::<f64>().ok()?)
        };
        if !allow_negative && (min.is_some_and(|v| v < 0.0) || max.is_some_and(|v| v < 0.0)) {
            return None;
        }
        Some((min, max))
    } else {
        let value = raw.parse::<f64>().ok()?;
        if !allow_negative && value < 0.0 {
            return None;
        }
        Some((Some(value), Some(value)))
    }
}

fn parse_selector_coord(raw: &str, base: f64) -> Option<f64> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('~') {
        if rest.is_empty() {
            Some(base)
        } else {
            rest.parse::<f64>().ok().map(|v| base + v)
        }
    } else {
        trimmed.parse::<f64>().ok()
    }
}

fn parse_selector(raw: &str) -> Result<(char, SelectorOptions), CommandSyntaxException> {
    let mut chars = raw.chars();
    if chars.next() != Some('@') {
        return Err(selector_error(
            "argument.entity.invalid",
            "Invalid name or UUID",
            None,
        ));
    }
    let selector = chars.next().unwrap_or(' ');
    if !matches!(selector, 'e' | 'p' | 'a' | 'r' | 's') {
        return Err(selector_error(
            "argument.entity.selector.unknown",
            "Unknown selector type '%s'",
            Some(&selector.to_string()),
        ));
    }
    let rest: String = chars.collect();
    let mut options = SelectorOptions::default();
    if rest.is_empty() {
        return Ok((selector, options));
    }
    let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err(selector_error(
            "argument.entity.options.unterminated",
            "Expected end of options",
            None,
        ));
    };
    for token in split_selector_options(inner) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let Some((key, raw_value)) = token.split_once('=') else {
            return Err(selector_error(
                "argument.entity.options.valueless",
                "Expected value for option '%s'",
                Some(token),
            ));
        };
        let key = key.trim();
        let value = selector_unquote(raw_value);
        match key {
            "type" => {
                let (negated, id) = match value.strip_prefix('!') {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, value.clone()),
                };
                let id = id.strip_prefix("minecraft:").unwrap_or(&id).to_string();
                options.type_filter = Some((negated, id));
            }
            "limit" => {
                let Some(limit) = value.parse::<i32>().ok() else {
                    return Err(selector_error(
                        "argument.entity.options.limit.toosmall",
                        "Limit must be at least 1",
                        None,
                    ));
                };
                if limit < 1 {
                    return Err(selector_error(
                        "argument.entity.options.limit.toosmall",
                        "Limit must be at least 1",
                        None,
                    ));
                }
                options.limit = Some(limit as usize);
            }
            "sort" => {
                options.sort = Some(match value.as_str() {
                    "arbitrary" => SelectorSort::Arbitrary,
                    "nearest" => SelectorSort::Nearest,
                    "furthest" => SelectorSort::Furthest,
                    "random" => SelectorSort::Random,
                    other => {
                        return Err(selector_error(
                            "argument.entity.options.sort.irreversible",
                            "Invalid or unknown sort type '%s'",
                            Some(other),
                        ))
                    }
                });
            }
            "distance" => {
                let Some(range) = parse_selector_range(&value, false) else {
                    return Err(selector_error(
                        "argument.entity.options.distance.negative",
                        "Distance cannot be negative",
                        None,
                    ));
                };
                options.distance = Some(range);
            }
            "x" => options.x = parse_selector_coord(&value, 0.0),
            "y" => options.y = parse_selector_coord(&value, 0.0),
            "z" => options.z = parse_selector_coord(&value, 0.0),
            "dx" => options.dx = value.parse::<f64>().ok(),
            "dy" => options.dy = value.parse::<f64>().ok(),
            "dz" => options.dz = value.parse::<f64>().ok(),
            "name" => {
                let (negated, name) = match value.strip_prefix('!') {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, value.clone()),
                };
                options.name_filter = Some((negated, name));
            }
            "gamemode" => {
                let Some(mode) = GameMode::parse(&value) else {
                    return Err(selector_error(
                        "argument.entity.options.mode.invalid",
                        "Invalid or unknown game mode '%s'",
                        Some(&value),
                    ));
                };
                options.gamemode = Some(mode);
            }
            "level" => {
                let Some(level) = value.parse::<i32>().ok() else {
                    return Err(selector_error(
                        "argument.entity.options.level.negative",
                        "Level shouldn't be negative",
                        None,
                    ));
                };
                if level < 0 {
                    return Err(selector_error(
                        "argument.entity.options.level.negative",
                        "Level shouldn't be negative",
                        None,
                    ));
                }
                options.level = Some(level);
            }
            "tag" => {
                let (negated, tag) = match value.strip_prefix('!') {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, value.clone()),
                };
                options.tag_filter = Some((negated, tag));
            }
            other => {
                return Err(selector_error(
                    "argument.entity.options.unknown",
                    "Unknown option '%s'",
                    Some(other),
                ));
            }
        }
    }
    // `x/y/z` relatives : la base est la position de la source ; stockée en
    // relatif ici puis résolue dans `select_entities`.
    Ok((selector, options))
}

/// Vrai si ce sélecteur peut désigner plusieurs entités (`EntityArgument`
/// « single » lève alors `argument.entity.toomany`).
pub fn selector_allows_multiple(raw: &str) -> bool {
    if !raw.starts_with('@') {
        return false;
    }
    let selector = raw.chars().nth(1).unwrap_or(' ');
    if !matches!(selector, 'e' | 'a') {
        return false;
    }
    if let Ok((_, options)) = parse_selector(raw) {
        if options.limit == Some(1) {
            return false;
        }
    }
    true
}

fn selector_source_entities(app: &crate::App, source: Option<&SourceEntity>) -> Vec<CommandEntity> {
    let mut out = Vec::new();
    if let Some(source) = source {
        out.push(CommandEntity::from_source(source));
    }
    out
}

/// Résout un sélecteur/`pseudo` en liste d'entités adressables.
///
/// `source_position` sert aux options `sort`, `distance` et coordonnées
/// relatives ; `source` est l'entité de la source (`@s`/`@p`).
pub fn select_entities(
    app: &crate::App,
    source: Option<&SourceEntity>,
    source_position: [f64; 3],
    raw: &str,
) -> Result<Vec<CommandEntity>, CommandSyntaxException> {
    if !raw.starts_with('@') {
        return Ok(if app.player.is_some() && app.player_name.eq_ignore_ascii_case(raw) {
            vec![CommandEntity::Player]
        } else {
            Vec::new()
        });
    }
    let (selector, mut options) = parse_selector(raw)?;
    // Coordonnées relatives `~` pour x/y/z.
    let resolve_coord = |raw_value: Option<f64>, base: f64| raw_value;
    let _ = (resolve_coord, &mut options);
    let mut entities: Vec<CommandEntity> = match selector {
        's' => selector_source_entities(app, source),
        'p' | 'a' | 'r' => {
            if app.player.is_some() {
                vec![CommandEntity::Player]
            } else {
                Vec::new()
            }
        }
        'e' => {
            let mut all = Vec::new();
            if app.player.is_some() {
                all.push(CommandEntity::Player);
            }
            all.extend((0..app.mobs.len()).map(CommandEntity::Mob));
            all.extend((0..app.worlds.boats.len()).map(CommandEntity::Boat));
            all.extend((0..app.worlds.minecarts.len()).map(CommandEntity::Minecart));
            all
        }
        _ => Vec::new(),
    };
    // Filtres.
    if let Some((negated, wanted)) = &options.type_filter {
        let wanted_norm = wanted.strip_prefix("minecraft:").unwrap_or(wanted);
        entities.retain(|entity| {
            let matched = command_entity_type_names(app, entity)
                .iter()
                .any(|name| name == wanted_norm);
            matched != *negated
        });
    }
    if let Some((negated, name)) = &options.name_filter {
        entities.retain(|entity| {
            let matched = matches!(entity, CommandEntity::Player)
                && app.player_name.eq_ignore_ascii_case(name);
            matched != *negated
        });
    }
    if let Some(mode) = options.gamemode {
        entities.retain(|entity| {
            matches!(entity, CommandEntity::Player) && app.game_mode == mode
        });
    }
    if let Some(level) = options.level {
        entities.retain(|entity| {
            matches!(entity, CommandEntity::Player)
                && app.worlds.experience.level == level
        });
    }
    if let Some((negated, tag)) = &options.tag_filter {
        let tags = crate::command::commands::player_tags(app);
        entities.retain(|entity| {
            let matched = matches!(entity, CommandEntity::Player) && tags.contains(tag);
            matched != *negated
        });
    }
    if let Some((min, max)) = options.distance {
        entities.retain(|entity| {
            let Some(pos) = command_entity_position(app, entity) else {
                return false;
            };
            let d = ((pos[0] - source_position[0]).powi(2)
                + (pos[1] - source_position[1]).powi(2)
                + (pos[2] - source_position[2]).powi(2))
            .sqrt();
            min.is_none_or(|v| d >= v) && max.is_none_or(|v| d <= v)
        });
    }
    // Boîte `x/y/z/dx/dy/dz` (coordonnées relatives `~` résolues sur place).
    if options.x.is_some()
        || options.y.is_some()
        || options.z.is_some()
        || options.dx.is_some()
        || options.dy.is_some()
        || options.dz.is_some()
    {
        // `parse_selector` a déjà résolu `~` avec base 0 ; on le refait
        // proprement depuis le texte brut pour les coordonnées relatives.
        let raw_options = raw
            .find('[')
            .and_then(|i| raw[i + 1..].strip_suffix(']'))
            .map(split_selector_options)
            .unwrap_or_default();
        let mut x = source_position[0];
        let mut y = source_position[1];
        let mut z = source_position[2];
        let mut dx = 0.0;
        let mut dy = 0.0;
        let mut dz = 0.0;
        for token in raw_options {
            let token = token.trim();
            let Some((key, raw_value)) = token.split_once('=') else {
                continue;
            };
            let value = selector_unquote(raw_value);
            match key.trim() {
                "x" => x = parse_selector_coord(&value, source_position[0]).unwrap_or(x),
                "y" => y = parse_selector_coord(&value, source_position[1]).unwrap_or(y),
                "z" => z = parse_selector_coord(&value, source_position[2]).unwrap_or(z),
                "dx" => dx = value.parse::<f64>().unwrap_or(0.0),
                "dy" => dy = value.parse::<f64>().unwrap_or(0.0),
                "dz" => dz = value.parse::<f64>().unwrap_or(0.0),
                _ => {}
            }
        }
        let min = [x.min(x + dx), y.min(y + dy), z.min(z + dz)];
        let max = [x.max(x + dx), y.max(y + dy), z.max(z + dz)];
        entities.retain(|entity| {
            let Some(pos) = command_entity_position(app, entity) else {
                return false;
            };
            (min[0]..=max[0]).contains(&pos[0])
                && (min[1]..=max[1]).contains(&pos[1])
                && (min[2]..=max[2]).contains(&pos[2])
        });
    }
    // Tri.
    let sort = options.sort.unwrap_or(SelectorSort::Arbitrary);
    match sort {
        SelectorSort::Nearest | SelectorSort::Furthest => {
            entities.sort_by(|a, b| {
                let da = command_entity_position(app, a)
                    .map(|p| {
                        (p[0] - source_position[0]).powi(2)
                            + (p[1] - source_position[1]).powi(2)
                            + (p[2] - source_position[2]).powi(2)
                    })
                    .unwrap_or(f64::INFINITY);
                let db = command_entity_position(app, b)
                    .map(|p| {
                        (p[0] - source_position[0]).powi(2)
                            + (p[1] - source_position[1]).powi(2)
                            + (p[2] - source_position[2]).powi(2)
                    })
                    .unwrap_or(f64::INFINITY);
                if sort == SelectorSort::Nearest {
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                }
            });
        }
        SelectorSort::Random => {
            // Mélange déterministe léger (le PRNG du monde n'est pas modifié
            // ici pour garder `&App`).
            let seed = app.rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let len = entities.len();
            if len > 1 {
                let mut state = seed | 1;
                for i in (1..len).rev() {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    let j = (state as usize) % (i + 1);
                    entities.swap(i, j);
                }
            }
        }
        SelectorSort::Arbitrary => {}
    }
    if let Some(limit) = options.limit {
        entities.truncate(limit);
    }
    Ok(entities)
}

/// Résout une cible « entité unique » (`EntityArgument.entity()`).
pub fn resolve_command_entity(
    app: &crate::App,
    ctx: &Context,
    raw: &str,
) -> Result<CommandEntity, CommandSyntaxException> {
    if selector_allows_multiple(raw) {
        return Err(CommandSyntaxException::simple(selector_tr(
            "argument.entity.toomany",
            "Only one entity is allowed, but the provided selector allows more than one",
        )));
    }
    let source_pos = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| app.player.as_ref().map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        }))
        .unwrap_or([0.0; 3]);
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    let mut entities = select_entities(app, source, source_pos, raw)?;
    if entities.is_empty() {
        return Err(CommandSyntaxException::simple(selector_tr(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    Ok(entities.remove(0))
}

/// Résout une liste d'entités (`EntityArgument.entities()`), sans lever si le
/// résultat est vide (l'appelant choisit son erreur : `No entity was found` /
/// `No player was found`).
pub fn resolve_command_entities(
    app: &crate::App,
    ctx: &Context,
    raw: &str,
) -> Result<Vec<CommandEntity>, CommandSyntaxException> {
    let source_pos = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| app.player.as_ref().map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        }))
        .unwrap_or([0.0; 3]);
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    select_entities(app, source, source_pos, raw)
}

/// Résout une sélection d'entités (`EntityArgument`) en la liste des entités
/// source représentables (une par entité retenue, dans l'ordre du sélecteur).
///
/// Le moteur énumère le joueur local, les mobs vivants et les véhicules ;
/// chaque entité devient une source séparée du `fork` `/execute` (Brigadier
/// `EntityArgument.getOptionalEntities`). Une sélection vide ou un sélecteur
/// invalide produit une liste vide (fork silencieux, comme Vanilla).
fn resolve_selection_all(
    app: &crate::App,
    source: &CommandSource,
    raw: &str,
) -> Vec<SourceEntity> {
    let role = source.entity.as_ref();
    select_entities(app, role, source.position, raw)
        .map(|entities| {
            entities
                .into_iter()
                .filter_map(|entity| entity.to_source(app))
                .collect()
        })
        .unwrap_or_default()
}

/// Position (pieds) et rotation d'une entité représentable.
///
/// Le wagonnet n'expose pas de lacet dans `world::vehicle::Minecart` : sa
/// rotation Vanilla n'est pas modélisée, donc `at`/`facing` sur un wagonnet
/// échoue (aucune source) plutôt que d'inventer un angle.
fn entity_pose(app: &crate::App, entity: &SourceEntity) -> Option<([f64; 3], f32, f32)> {
    match entity {
        SourceEntity::Player(_) => app.player.as_ref().map(|p| {
            (
                [
                    p.position.x as f64,
                    p.position.y as f64,
                    p.position.z as f64,
                ],
                p.camera.yaw,
                p.camera.pitch,
            )
        }),
        SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Boat(index)) => {
            app.worlds.boats.get(*index).map(|boat| {
                (
                    [
                        boat.position.x as f64,
                        boat.position.y as f64,
                        boat.position.z as f64,
                    ],
                    boat.yaw,
                    0.0,
                )
            })
        }
        SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Minecart(_)) => None,
        SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Horse(index)) => {
            app.mobs.get(*index).map(|mob| {
                (
                    [
                        mob.position.x as f64,
                        mob.position.y as f64,
                        mob.position.z as f64,
                    ],
                    mob.yaw,
                    mob.head_pitch,
                )
            })
        }
        SourceEntity::Mob { index, .. } => app.mobs.get(*index).map(|mob| {
            (
                [
                    mob.position.x as f64,
                    mob.position.y as f64,
                    mob.position.z as f64,
                ],
                mob.yaw,
                mob.head_pitch,
            )
        }),
    }
}

/// Position d'une entité pour `facing entity … <feet|eyes>`.
fn entity_anchor(app: &crate::App, entity: &SourceEntity, eyes: bool) -> Option<[f64; 3]> {
    let (mut position, _, _) = entity_pose(app, entity)?;
    if eyes {
        position[1] += entity.eye_height();
    }
    Some(position)
}

/// `ExecuteCommand.createRelationOperations` : entités liées à `current`.
///
/// Chaque opération relationnelle est un `fork` Brigadier : `owner`,
/// `leasher`, `target`, `attacker`, `vehicle`, `controller` et `origin` sont
/// un-à-un (`expandOneToOneEntityRelation`), `passengers` est un-à-plusieurs
/// (`expandOneToManyEntityRelation`). Le joueur local n'a d'état moteur que
/// pour `vehicle` (`Player.vehicle`) ; les relations absentes ou non
/// applicables produisent un fork vide, comme Vanilla.
fn resolve_relations(
    app: &crate::App,
    current: Option<&SourceEntity>,
    relation: Relation,
) -> Vec<SourceEntity> {
    let Some(current) = current else {
        return Vec::new();
    };
    match current {
        SourceEntity::Player(_) => match relation {
            Relation::Vehicle => app
                .player
                .as_ref()
                .and_then(|p| p.riding)
                .map(SourceEntity::Vehicle)
                .into_iter()
                .collect(),
            // `LivingEntity` est `Attackable`, mais le moteur ne stocke pas
            // `lastHurtByMob` pour le joueur : relation absente.
            Relation::Attacker
            | Relation::Target
            | Relation::Leasher
            | Relation::Origin
            | Relation::Controller
            | Relation::Passengers
            | Relation::Owner => Vec::new(),
        },
        SourceEntity::Vehicle(vehicle) => match relation {
            Relation::Passengers => vehicle_passengers(app, *vehicle),
            Relation::Controller => vehicle_controller(app, *vehicle).into_iter().collect(),
            // Un cheval (Mob) peut être attaché au joueur : `Mob.getLeashHolder`
            // est modélisé (`entity::leash`). Les autres véhicules ne le sont
            // pas, et un nœud de clôture n'est pas une entité adressable.
            Relation::Leasher => vehicle_leasher(app, *vehicle).into_iter().collect(),
            // `OwnableEntity` : un cheval apprivoisé possède un propriétaire.
            Relation::Owner => match vehicle {
                crate::world::vehicle::VehicleRef::Horse(index) => {
                    mob_owner_source(app, *index).into_iter().collect()
                }
                _ => Vec::new(),
            },
            // Un véhicule n'est pas lui-même monté, et ne porte ni cible, ni
            // attaquant, ni origine dans l'état du moteur.
            Relation::Vehicle
            | Relation::Attacker
            | Relation::Target
            | Relation::Origin => Vec::new(),
        },
        SourceEntity::Mob { index, .. } => match relation {
            Relation::Owner => mob_owner_source(app, *index).into_iter().collect(),
            Relation::Vehicle => mob_vehicle_source(app, *index).into_iter().collect(),
            Relation::Leasher => app
                .mobs
                .get(*index)
                .and_then(|mob| match mob.leash.as_ref()? {
                    crate::entity::leash::LeashHolder::Player { .. } => app
                        .player
                        .as_ref()
                        .map(|_| SourceEntity::Player(app.player_name.clone())),
                    crate::entity::leash::LeashHolder::Mob { uid, .. } => app
                        .mobs
                        .iter()
                        .position(|m| m.uid == *uid)
                        .map(|index| SourceEntity::Mob {
                            index,
                            kind: app.mobs[index].kind,
                        }),
                    crate::entity::leash::LeashHolder::Knot { .. } => None,
                })
                .into_iter()
                .collect(),
            Relation::Passengers => mob_passengers(app, *index),
            Relation::Controller => {
                let passengers = mob_passengers(app, *index);
                if passengers.len() == 1 && passengers[0].is_player() {
                    passengers
                } else {
                    Vec::new()
                }
            }
            Relation::Target => app
                .mobs
                .get(*index)
                .and_then(|mob| mob.ai.target)
                .and_then(|id| entity_id_to_source(app, id))
                .into_iter()
                .collect(),
            Relation::Attacker => app
                .mobs
                .get(*index)
                .and_then(|mob| mob.ai.last_hurt_by_mob)
                .and_then(|id| entity_id_to_source(app, id))
                .into_iter()
                .collect(),
            // `TraceableEntity.getOwner()` : un mob n'est pas une entité
            // traçante en Vanilla (seuls projectiles/cristaux le sont).
            Relation::Origin => Vec::new(),
        },
    }
}

/// Résout un `EntityId` moteur (`Mob.getTarget`/`getLastAttacker`) vers la
/// source de commande correspondante. Le joueur local n'existe que s'il est
/// présent dans l'`App` (comme une entité Vanilla retirée) ; un mob disparu
/// renvoie `None` (cible invalide).
fn entity_id_to_source(app: &crate::App, id: crate::entity::ai::entity_view::EntityId) -> Option<SourceEntity> {
    if id.is_player() {
        return app
            .player
            .as_ref()
            .map(|_| SourceEntity::Player(app.player_name.clone()));
    }
    let index = app.mobs.iter().position(|mob| mob.uid == id.0)?;
    Some(SourceEntity::Mob {
        index,
        kind: app.mobs[index].kind,
    })
}

/// UUID du joueur local (import Java sinon UUID natif [0;4]).
pub(crate) fn local_player_uuid(app: &crate::App) -> [i32; 4] {
    app.java_player_source
        .as_ref()
        .and_then(|p| p.uuid)
        .unwrap_or(crate::entity::villager::LOCAL_PLAYER_UUID)
}

/// `OwnableEntity.getOwner()` d'un mob apprivoisé : seul le joueur local est
/// représentable ; un propriétaire inconnu/UUID tiers ne produit aucune source.
fn mob_owner_source(app: &crate::App, index: usize) -> Option<SourceEntity> {
    let mob = app.mobs.get(index)?;
    let owner = match mob.kind {
        crate::entity::registry::MobKind::Wolf
        | crate::entity::registry::MobKind::Cat
        | crate::entity::registry::MobKind::Parrot => {
            mob.tame.then_some(mob.owner).flatten()
        }
        kind if crate::entity::mob::is_horse_like(kind) => {
            mob.horse_tamed.then_some(mob.horse_owner).flatten()
        }
        _ => None,
    }?;
    let player_uuid = local_player_uuid(app);
    if owner != player_uuid || app.player.is_none() {
        return None;
    }
    Some(SourceEntity::Player(app.player_name.clone()))
}

/// `Entity.getVehicle()` d'un mob (mob monté, ou passager d'un bateau /
/// wagonnet — passager id `index+1`, `0` réservé au joueur).
fn mob_vehicle_source(app: &crate::App, index: usize) -> Option<SourceEntity> {
    let mob = app.mobs.get(index)?;
    if let Some(vehicle_index) = mob.ai.riding {
        let vehicle = app.mobs.get(vehicle_index)?;
        return if crate::entity::mob::is_horse_like(vehicle.kind)
            || vehicle.kind == crate::entity::registry::MobKind::Camel
        {
            Some(SourceEntity::Vehicle(
                crate::world::vehicle::VehicleRef::Horse(vehicle_index),
            ))
        } else {
            Some(SourceEntity::Mob {
                index: vehicle_index,
                kind: vehicle.kind,
            })
        };
    }
    let passenger = index as u32 + 1;
    if app
        .worlds
        .boats
        .iter()
        .position(|boat| boat.passengers.iter().any(|p| *p == Some(passenger)))
        .is_some()
    {
        let boat = app
            .worlds
            .boats
            .iter()
            .position(|boat| boat.passengers.iter().any(|p| *p == Some(passenger)))?;
        return Some(SourceEntity::Vehicle(
            crate::world::vehicle::VehicleRef::Boat(boat),
        ));
    }
    if app
        .worlds
        .minecarts
        .iter()
        .any(|cart| cart.passengers.iter().any(|p| *p == Some(passenger)))
    {
        let cart = app
            .worlds
            .minecarts
            .iter()
            .position(|cart| cart.passengers.iter().any(|p| *p == Some(passenger)))?;
        return Some(SourceEntity::Vehicle(
            crate::world::vehicle::VehicleRef::Minecart(cart),
        ));
    }
    None
}

/// Passagers d'un mob : joueur monté sur un cheval + mobs dont `ai.riding`
/// pointe (directement) sur `index`.
fn mob_passengers(app: &crate::App, index: usize) -> Vec<SourceEntity> {
    let mut out = Vec::new();
    if let Some(mob) = app.mobs.get(index) {
        if (crate::entity::mob::is_horse_like(mob.kind)
            || mob.kind == crate::entity::registry::MobKind::Camel)
            && app.player.as_ref().and_then(|p| p.riding)
                == Some(crate::world::vehicle::VehicleRef::Horse(index))
        {
            out.push(SourceEntity::Player(app.player_name.clone()));
        }
    }
    for (i, mob) in app.mobs.iter().enumerate() {
        if i == index || mob.ai.riding != Some(index) {
            continue;
        }
        out.push(SourceEntity::Mob {
            index: i,
            kind: mob.kind,
        });
    }
    out
}

/// Passagers d'un véhicule (`Entity.getPassengers`).
///
/// Les sièges stockent des ids d'entité opaques (`PassengerId`) : `0` est le
/// joueur local (cf. `app::mobs`), `index + 1` un mob de `App::mobs` (cf.
/// `mob_passenger_id` dans `commands.rs`). Un id sans entité vivante
/// correspondante est ignoré (équivalent d'un passager retiré, `isRemoved`).
fn vehicle_passengers(
    app: &crate::App,
    vehicle: crate::world::vehicle::VehicleRef,
) -> Vec<SourceEntity> {
    let player = || SourceEntity::Player(app.player_name.clone());
    let mob = |id: crate::world::vehicle::PassengerId| {
        (id > 0)
            .then(|| app.mobs.get((id - 1) as usize).map(|mob| SourceEntity::Mob {
                index: (id - 1) as usize,
                kind: mob.kind,
            }))
            .flatten()
    };
    match vehicle {
        crate::world::vehicle::VehicleRef::Boat(index) => {
            let Some(boat) = app.worlds.boats.get(index) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for passenger in boat.passengers.iter().flatten() {
                if *passenger == 0 {
                    if app.player.is_some() {
                        out.push(player());
                    }
                } else if let Some(source) = mob(*passenger) {
                    out.push(source);
                }
            }
            out
        }
        crate::world::vehicle::VehicleRef::Minecart(index) => {
            let Some(cart) = app.worlds.minecarts.get(index) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for passenger in cart.passengers.iter().flatten() {
                if *passenger == 0 {
                    if app.player.is_some() {
                        out.push(player());
                    }
                } else if let Some(source) = mob(*passenger) {
                    out.push(source);
                }
            }
            out
        }
        crate::world::vehicle::VehicleRef::Horse(index) => mob_passengers(app, index),
    }
}

/// `Entity.getControllingPassenger()` du véhicule : premier passager s'il est
/// joueur (`Boat`/`Minecart`) ou cavalier du cheval.
fn vehicle_controller(
    app: &crate::App,
    vehicle: crate::world::vehicle::VehicleRef,
) -> Option<SourceEntity> {
    let is_player = |id: &Option<crate::world::vehicle::PassengerId>| *id == Some(0);
    match vehicle {
        crate::world::vehicle::VehicleRef::Boat(index) => {
            let boat = app.worlds.boats.get(index)?;
            (app.player.is_some() && is_player(&boat.passengers[0]))
                .then(|| SourceEntity::Player(app.player_name.clone()))
        }
        crate::world::vehicle::VehicleRef::Minecart(index) => {
            let cart = app.worlds.minecarts.get(index)?;
            (app.player.is_some() && is_player(&cart.passengers[0]))
                .then(|| SourceEntity::Player(app.player_name.clone()))
        }
        crate::world::vehicle::VehicleRef::Horse(index) => (app.player.is_some()
            && app.player.as_ref().and_then(|p| p.riding)
                == Some(crate::world::vehicle::VehicleRef::Horse(index)))
        .then(|| SourceEntity::Player(app.player_name.clone())),
    }
}

/// `Mob.getLeashHolder()` d'un cheval monté (`entity::leash`).
///
/// Seul un support joueur est une entité représentable ; un nœud de clôture
/// (`LeashHolder::Knot`) n'existe pas comme entité dans le moteur, donc il ne
/// produit aucune source.
fn vehicle_leasher(
    app: &crate::App,
    vehicle: crate::world::vehicle::VehicleRef,
) -> Option<SourceEntity> {
    let crate::world::vehicle::VehicleRef::Horse(index) = vehicle else {
        return None;
    };
    let mob = app.mobs.get(index)?;
    match mob.leash.as_ref()? {
        crate::entity::leash::LeashHolder::Player { .. } => {
            app.player.as_ref()?;
            Some(SourceEntity::Player(app.player_name.clone()))
        }
        crate::entity::leash::LeashHolder::Mob { uid, .. } => {
            let index = app.mobs.iter().position(|m| m.uid == *uid)?;
            Some(SourceEntity::Mob {
                index,
                kind: app.mobs[index].kind,
            })
        }
        crate::entity::leash::LeashHolder::Knot { .. } => None,
    }
}

/// Résout les sources effectives en appliquant les `SourceOp` dans l'ordre.
///
/// Chaque opération `fork` (`as`, `at`, `positioned as`, `rotated as`,
/// `facing entity`, `on`, `summon`…) transforme la liste courante de sources :
/// une source produit zéro, une ou plusieurs sources, exactement comme les
/// `RedirectModifier` de Brigadier (liste vide = fork vide, aucune exécution).
/// Les opérations `redirect` (`positioned`, `rotated`, `align`, `anchored`,
/// `in`) s'appliquent à chaque source sans changer leur nombre. Une erreur
/// (position hors monde/non chargée, dimension non chargée) remonte comme un
/// échec de la commande, avant le `run` (Vanilla
/// `BlockPosArgument.ERROR_NOT_LOADED`).
fn resolve_sources(
    app: &mut crate::App,
    ctx: &Context,
) -> Result<Vec<CommandSource>, CommandSyntaxException> {
    let (base_pos, base_yaw, base_pitch, base_entity, base_dimension) =
        if let Some(src) = &ctx.source_override {
            (
                src.position,
                src.yaw,
                src.pitch,
                src.entity.clone(),
                src.dimension,
            )
        } else {
            match &app.player {
                Some(p) => (
                    [
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    ],
                    p.camera.yaw,
                    p.camera.pitch,
                    Some(SourceEntity::Player(app.player_name.clone())),
                    app.world
                        .lock()
                        .map(|w| w.dimension)
                        .unwrap_or(crate::world::gen::dimension::Dimension::Overworld),
                ),
                None => (
                    [0.0, 0.0, 0.0],
                    0.0,
                    0.0,
                    None,
                    app.world
                        .lock()
                        .map(|w| w.dimension)
                        .unwrap_or(crate::world::gen::dimension::Dimension::Overworld),
                ),
            }
        };
    let base = CommandSource {
        position: base_pos,
        yaw: base_yaw,
        pitch: base_pitch,
        eyes: false,
        entity: base_entity,
        dimension: base_dimension,
    };
    let mut sources = vec![base];
    for op in &ctx.source_ops {
        let mut next: Vec<CommandSource> = Vec::new();
        for source in sources {
            match op {
                SourceOp::As(targets) => {
                    for entity in resolve_selection_all(app, &source, targets) {
                        let mut out = source.clone();
                        out.entity = Some(entity);
                        next.push(out);
                    }
                }
                SourceOp::At(targets) => {
                    for entity in resolve_selection_all(app, &source, targets) {
                        let Some((position, yaw, pitch)) = entity_pose(app, &entity) else {
                            continue;
                        };
                        let mut out = source.clone();
                        out.position = position;
                        out.yaw = yaw;
                        out.pitch = pitch;
                        next.push(out);
                    }
                }
                SourceOp::Positioned(coords) => {
                    let mut out = source.clone();
                    out.position = coords.resolve(out.position, out.yaw, out.pitch);
                    next.push(out);
                }
                SourceOp::PositionedAs(targets) => {
                    for entity in resolve_selection_all(app, &source, targets) {
                        let Some((position, _, _)) = entity_pose(app, &entity) else {
                            continue;
                        };
                        let mut out = source.clone();
                        out.position = position;
                        next.push(out);
                    }
                }
                SourceOp::PositionedIn(dimension) => {
                    let key = normalize_dimension(dimension);
                    let Some(key) = crate::world::dimension_key::DimensionKey::parse(&key) else {
                        return Err(CommandSyntaxException::simple(format!(
                            "Unknown dimension '{}'",
                            dimension
                        )));
                    };
                    let (current_key, current_dimension) = {
                        let world = app
                            .world
                            .lock()
                            .map_err(|_| CommandSyntaxException::simple("World lock poisoned"))?;
                        (world.dimension_key, world.dimension)
                    };
                    if key != current_key {
                        // `CommandSourceStack.withLevel` change de `ServerLevel` ;
                        // le moteur n'en charge qu'un à la fois (aucune résolution
                        // multi-niveaux en mémoire). Échouer explicitement plutôt
                        // que d'exécuter dans la mauvaise dimension.
                        return Err(CommandSyntaxException::simple(format!(
                            "Cannot execute in dimension '{}': only '{}' is loaded",
                            key, current_key
                        )));
                    }
                    let mut out = source;
                    out.dimension = current_dimension;
                    next.push(out);
                }
                SourceOp::PositionedOver(heightmap) => {
                    let x = source.position[0].floor() as i32;
                    let z = source.position[2].floor() as i32;
                    let world = app
                        .world
                        .lock()
                        .map_err(|_| CommandSyntaxException::simple("World lock poisoned"))?;
                    if world.get_chunk(x.div_euclid(16), z.div_euclid(16)).is_none() {
                        return Err(CommandSyntaxException::simple(
                            "That position is not loaded",
                        ));
                    }
                    let y = heightmap_y(&world, heightmap, x, z) as f64;
                    drop(world);
                    let mut out = source;
                    out.position[1] = y;
                    next.push(out);
                }
                SourceOp::Rotated(yaw, pitch) => {
                    let mut out = source;
                    out.yaw = if yaw.is_relative() {
                        (out.yaw as f64 + yaw.value()) as f32
                    } else {
                        yaw.value() as f32
                    };
                    out.pitch = if pitch.is_relative() {
                        (out.pitch as f64 + pitch.value()) as f32
                    } else {
                        pitch.value() as f32
                    };
                    next.push(out);
                }
                SourceOp::RotatedAs(targets) => {
                    for entity in resolve_selection_all(app, &source, targets) {
                        let Some((_, yaw, pitch)) = entity_pose(app, &entity) else {
                            continue;
                        };
                        let mut out = source.clone();
                        out.yaw = yaw;
                        out.pitch = pitch;
                        next.push(out);
                    }
                }
                SourceOp::FacingPos(coords) => {
                    let target = coords.resolve(source.position, source.yaw, source.pitch);
                    let (yaw, pitch) = look_towards(source.anchor_position(), target);
                    let mut out = source;
                    out.yaw = yaw;
                    out.pitch = pitch;
                    next.push(out);
                }
                SourceOp::FacingEntity(targets, anchor) => {
                    for entity in resolve_selection_all(app, &source, targets) {
                        let Some(target) = entity_anchor(app, &entity, anchor == "eyes") else {
                            continue;
                        };
                        let (yaw, pitch) = look_towards(source.anchor_position(), target);
                        let mut out = source.clone();
                        out.yaw = yaw;
                        out.pitch = pitch;
                        next.push(out);
                    }
                }
                SourceOp::On(relation) => {
                    for entity in resolve_relations(app, source.entity.as_ref(), *relation) {
                        let mut out = source.clone();
                        out.entity = Some(entity);
                        next.push(out);
                    }
                }
                SourceOp::Align(axes) => {
                    let mut out = source;
                    for (i, axis) in [(0usize, 'x'), (1, 'y'), (2, 'z')] {
                        if axes.contains(axis) {
                            out.position[i] = out.position[i].floor();
                        }
                    }
                    next.push(out);
                }
                SourceOp::Anchored(anchor) => {
                    let mut out = source;
                    out.eyes = anchor == "eyes";
                    next.push(out);
                }
                SourceOp::Summon(entity_type) => {
                    // `ExecuteCommand.spawnEntityAndRedirect` : `SummonCommand
                    // .createEntity(...)` puis `withEntity(entity)`. La position et
                    // la rotation de la source sont conservées.
                    let name = entity_type
                        .strip_prefix("minecraft:")
                        .unwrap_or(entity_type);
                    let Some(kind) = crate::entity::registry::MobKind::from_name(name) else {
                        return Err(CommandSyntaxException::simple(
                            super::commands::msg(
                                "commands.summon.failed",
                                "Unable to summon entity",
                            ),
                        ));
                    };
                    let pos = source.position;
                    let (bx, by, bz) = (
                        pos[0].floor() as i64,
                        pos[1].floor() as i64,
                        pos[2].floor() as i64,
                    );
                    if by < -20_000_000
                        || by >= 20_000_000
                        || bx < -30_000_000
                        || bx >= 30_000_000
                        || bz < -30_000_000
                        || bz >= 30_000_000
                    {
                        return Err(CommandSyntaxException::simple(
                            super::commands::msg(
                                "commands.summon.invalidPosition",
                                "Invalid position for summon",
                            ),
                        ));
                    }
                    let position =
                        cgmath::Vector3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32);
                    let mob = crate::entity::mob::Mob::new(kind, position, &mut app.rng);
                    app.mobs.push(mob);
                    let index = app.mobs.len() - 1;
                    let mut out = source;
                    out.entity = Some(SourceEntity::Mob { index, kind });
                    next.push(out);
                }
            }
        }
        sources = next;
        if sources.is_empty() {
            return Ok(Vec::new());
        }
    }
    Ok(sources)
}

/// `ServerLevel.getHeight(Heightmap.Types, x, z)` : premier Y disponible
/// au-dessus de la colonne, calculé sur les blocs réels du monde.
///
/// Prédicats identiques à `Heightmap.Types` (1.20.1) : `WORLD_SURFACE` =
/// non-air, `OCEAN_FLOOR` = collision, `MOTION_BLOCKING` = collision ou
/// fluide, `MOTION_BLOCKING_NO_LEAVES` = idem sans les feuilles. La borne
/// haute est `dimension.min_y() + dimension.height()`.
fn heightmap_y(world: &crate::world::world::World, heightmap: &str, x: i32, z: i32) -> i32 {
    let min_y = world.dimension.min_y();
    let max_y = min_y + world.dimension.height();
    for y in (min_y..max_y).rev() {
        let block = world.get_block_world(x, y, z);
        let air = block == crate::world::chunk::BLOCK_AIR
            || matches!(
                crate::minecraft_data::block_name(block),
                "air" | "cave_air" | "void_air"
            );
        if air {
            continue;
        }
        let solid = crate::minecraft_data::collision_boxes(block)
            .map(|boxes| !boxes.is_empty())
            .unwrap_or(false);
        let fluid = crate::minecraft_data::is_fluid(block);
        let leaves = crate::minecraft_data::block_name(block).ends_with("leaves");
        let opaque = match heightmap {
            "world_surface" => true,
            "ocean_floor" => solid,
            "motion_blocking" => solid || fluid,
            "motion_blocking_no_leaves" => (solid || fluid) && !leaves,
            _ => false,
        };
        if opaque {
            return y + 1;
        }
    }
    min_y
}

/// Rotation (yaw, pitch) regardant de `from` vers `to` (convention moteur).
fn look_towards(from: [f64; 3], to: [f64; 3]) -> (f32, f32) {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len <= 1e-6 {
        return (0.0, 0.0);
    }
    (
        d[2].atan2(d[0]).to_degrees() as f32,
        (-d[1] / len).asin().to_degrees() as f32,
    )
}

/// Vrai si la sélection d'entités contient le joueur local.
fn entity_selection_matches_player(app: &crate::App, raw: &str) -> bool {
    if raw == "@e" {
        // `@e` désigne toutes les entités : le joueur en fait partie.
        return true;
    }
    app.player_name.eq_ignore_ascii_case(raw) || matches!(raw, "@s" | "@p" | "@a" | "@r")
}

/// Nombre d'entités désignées (sous-ensemble : joueur + mobs pour `@e`).
pub fn entity_count(app: &crate::App, raw: &str) -> usize {
    entity_selection_count(app, None, [0.0; 3], raw)
}

/// Nombre d'entités désignées dans le contexte d'une commande (`@s` suit
/// l'entité source, `@e[...]` applique les options par rapport à sa position).
pub fn entity_count_in_context(app: &crate::App, ctx: &Context, raw: &str) -> usize {
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    let pos = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .unwrap_or([0.0; 3]);
    entity_selection_count(app, source, pos, raw)
}

fn entity_selection_count(
    app: &crate::App,
    source: Option<&SourceEntity>,
    source_pos: [f64; 3],
    raw: &str,
) -> usize {
    if raw == "@e" {
        return app.mobs.len() + usize::from(app.player.is_some());
    }
    if raw.contains('[') || matches!(raw, "@s" | "@p" | "@a" | "@r") {
        if raw.contains('[') || raw == "@s" {
            let pos = source_pos;
            if let Ok(entities) = select_entities(app, source, pos, raw) {
                return entities.len();
            }
        }
    }
    usize::from(entity_selection_matches_player(app, raw))
}

/// `/execute if predicate <id>` : `ExecuteCommand.checkCustomPredicate`
/// (`LootParams` COMMAND : `ORIGIN` = position de la source, `THIS_ENTITY` =
/// entité source si elle existe). Renvoie `Unknown predicate: %s` si le
/// prédicat n'est pas chargé (data pack absent ou JSON invalide).
fn predicate_condition_eval(
    app: &crate::App,
    ctx: &Context,
    id: &str,
) -> Result<bool, CommandSyntaxException> {
    let predicate = {
        let world = app
            .world
            .lock()
            .map_err(|_| CommandSyntaxException::simple("World lock poisoned"))?;
        world.data_packs.predicate(id).cloned()
    };
    let Some(predicate) = predicate else {
        return Err(CommandSyntaxException::simple(format!(
            "Unknown predicate: {}",
            crate::world::data_pack::normalize_function_id(id)
        )));
    };
    let origin = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| {
            app.player.as_ref().map(|p| {
                [
                    p.position.x as f64,
                    p.position.y as f64,
                    p.position.z as f64,
                ]
            })
        })
        .unwrap_or([0.0; 3]);
    let location = app.command_location_snapshot(origin[0], origin[1], origin[2]);
    let origin_tuple = Some((origin[0], origin[1], origin[2]));
    let entity_snapshot = match &ctx.source.as_ref().and_then(|s| s.entity.clone()) {
        Some(SourceEntity::Player(_)) => app.command_self_entity_snapshot(origin_tuple),
        Some(SourceEntity::Mob { index, .. }) => {
            app.command_mob_entity_snapshot(*index, origin_tuple)
        }
        Some(SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Horse(index))) => {
            app.command_mob_entity_snapshot(*index, origin_tuple)
        }
        Some(SourceEntity::Vehicle(_)) => None,
        None => None,
    };
    Ok(crate::advancements::loot_condition_matches_json(
        &predicate,
        &location,
        entity_snapshot.as_ref(),
        &|x, y, z| Some(app.command_location_snapshot(x, y, z)),
    ))
}

/// `char->axes` : la condition est-elle remplie ?
fn condition_holds(app: &crate::App, ctx: &Context, kind: &ConditionKind) -> bool {
    match kind {
        ConditionKind::Block { pos, block } => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = pos.resolve_block(origin, yaw, pitch);
            let Ok(world) = app.world.lock() else {
                return false;
            };
            if world.get_chunk(p[0].div_euclid(16), p[2].div_euclid(16)).is_none() {
                return false;
            }
            let state = world.get_state_world(p[0], p[1], p[2]);
            if !block.matches_state(state) {
                return false;
            }
            if !block.requires_nbt() {
                return true;
            }
            // `BlockInWorld.getEntity().saveWithFullMetadata()` + `compareNbt`.
            let nbt = super::commands::block_nbt_in(&world, (p[0], p[1], p[2]));
            block.test(state, nbt.as_ref())
        }
        ConditionKind::Blocks {
            start,
            end,
            destination,
            masked,
        } => check_regions(app, ctx, start, end, destination, *masked).is_some(),
        ConditionKind::Entity { targets } => {
            let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
            let pos = ctx
                .source
                .as_ref()
                .map(|s| s.position)
                .unwrap_or([0.0; 3]);
            entity_selection_count(app, source, pos, targets) > 0
        }
        ConditionKind::Predicate { id } => {
            predicate_condition_eval(app, ctx, id).unwrap_or(false)
        }
        ConditionKind::Score {
            target,
            target_objective,
            op,
            source,
            source_objective,
        } => {
            let target = crate::command::commands::scoreboard_target_pub(app, target);
            let source = crate::command::commands::scoreboard_target_pub(app, source);
            let Ok(world) = app.world.lock() else {
                return false;
            };
            let a = world.scoreboard.get_score(target_objective, &target);
            let b = world.scoreboard.get_score(source_objective, &source);
            match (a, b) {
                (Some(a), Some(b)) => match op {
                    ScoreOp::Eq => a == b,
                    ScoreOp::Lt => a < b,
                    ScoreOp::Le => a <= b,
                    ScoreOp::Gt => a > b,
                    ScoreOp::Ge => a >= b,
                },
                _ => false,
            }
        }
        ConditionKind::ScoreMatches {
            target,
            objective,
            min,
            max,
        } => {
            let target = crate::command::commands::scoreboard_target_pub(app, target);
            let Ok(world) = app.world.lock() else {
                return false;
            };
            match world.scoreboard.get_score(objective, &target) {
                Some(score) => {
                    min.map_or(true, |m| score >= m) && max.map_or(true, |m| score <= m)
                }
                None => false,
            }
        }
        ConditionKind::Data { target, path } => {
            super::commands::nbt_condition_holds(app, ctx, target, path)
        }
        // `ExecuteCommand.isChunkLoaded` : le chunk existe-t-il ? (écart
        // documenté : sans statut `ENTITY_TICKING`, un chunk présent compte
        // comme chargé).
        ConditionKind::Loaded(coords) => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = coords.resolve_block(origin, yaw, pitch);
            let Ok(world) = app.world.lock() else {
                return false;
            };
            world.get_chunk(p[0].div_euclid(16), p[2].div_euclid(16)).is_some()
        }
        // `DimensionArgument.getDimension(...) == source.getLevel()`.
        ConditionKind::Dimension(dimension) => {
            let key = crate::world::dimension_key::DimensionKey::parse(&normalize_dimension(
                dimension,
            ));
            let Ok(world) = app.world.lock() else {
                return false;
            };
            key == Some(world.dimension_key)
        }
        // `ResourceOrTagArgument.test(level.getBiome(pos))`.
        ConditionKind::Biome { pos, biome } => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = pos.resolve_block(origin, yaw, pitch);
            let Ok(world) = app.world.lock() else {
                return false;
            };
            // Surcharges `/fillbiome` comprises : biome effectif du monde à la
            // cellule quart (y local moteur).
            let Some(id) = world.biome_id_at_quart(p[0] >> 2, p[1] >> 2, p[2] >> 2) else {
                return false;
            };
            let (is_tag, name) = super::commands::split_resource_or_tag(biome);
            if is_tag {
                let seed = world.generator.seed();
                let dimension = world.dimension;
                drop(world);
                crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
                    gen.structures.biome_tags.get(&name).contains(&id)
                })
                .unwrap_or(false)
            } else {
                crate::world::gen::biome_key(id) == name
            }
        }
    }
}

/// Évaluation publique d'une condition (utilisée par les exécuteurs de
/// condition nue de `/execute`).
pub fn condition_matches(
    app: &crate::App,
    ctx: &Context,
    condition: &Condition,
) -> Result<bool, CommandSyntaxException> {
    condition_eval(app, ctx, &condition.kind)
}

/// `arguments.objective.notFound` : objectif scoreboard absent.
fn objective_exists(
    app: &crate::App,
    objective: &str,
) -> Result<(), CommandSyntaxException> {
    let Ok(world) = app.world.lock() else {
        return Ok(());
    };
    if world.scoreboard.objective(objective).is_none() {
        let mut message = tr(
            "arguments.objective.notFound",
            "Unknown scoreboard objective '%s'",
        )
        .to_string();
        message = message.replacen("%s", objective, 1);
        return Err(CommandSyntaxException::simple(message));
    }
    Ok(())
}

/// Évaluation d'une condition, avec les erreurs Vanilla (`toobig`,
/// position non chargée).
fn condition_eval(
    app: &crate::App,
    ctx: &Context,
    kind: &ConditionKind,
) -> Result<bool, CommandSyntaxException> {
    match kind {
        ConditionKind::Block { pos, .. } => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = pos.resolve_block(origin, yaw, pitch);
            if p[1] < 0 || p[1] >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
                return Err(CommandSyntaxException::simple(tr(
                    "argument.pos.outofworld",
                    "That position is out of this world!",
                )));
            }
            let Ok(world) = app.world.lock() else {
                return Ok(false);
            };
            if world
                .get_chunk(p[0].div_euclid(16), p[2].div_euclid(16))
                .is_none()
            {
                return Err(CommandSyntaxException::simple(tr(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
            drop(world);
            Ok(condition_holds(app, ctx, kind))
        }
        // `BlockPosArgument.getLoadedBlockPos` de `if biome`.
        ConditionKind::Biome { pos, .. } => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = pos.resolve_block(origin, yaw, pitch);
            if p[1] < 0 || p[1] >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
                return Err(CommandSyntaxException::simple(tr(
                    "argument.pos.outofworld",
                    "That position is out of this world!",
                )));
            }
            let Ok(world) = app.world.lock() else {
                return Ok(false);
            };
            if world
                .get_chunk(p[0].div_euclid(16), p[2].div_euclid(16))
                .is_none()
            {
                return Err(CommandSyntaxException::simple(tr(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
            drop(world);
            Ok(condition_holds(app, ctx, kind))
        }
        ConditionKind::Predicate { id } => predicate_condition_eval(app, ctx, id),
        ConditionKind::Blocks {
            start,
            end,
            destination,
            masked,
        } => Ok(check_regions_result(app, ctx, start, end, destination, *masked)?.is_some()),
        ConditionKind::Score {
            target_objective,
            source_objective,
            ..
        } => {
            objective_exists(app, target_objective)?;
            objective_exists(app, source_objective)?;
            Ok(condition_holds(app, ctx, kind))
        }
        ConditionKind::ScoreMatches { objective, .. } => {
            objective_exists(app, objective)?;
            Ok(condition_holds(app, ctx, kind))
        }
        other => Ok(condition_holds(app, ctx, other)),
    }
}

/// `/execute if blocks` : compare `start..end` à la région à partir de/// `destination`. Renvoie le nombre de blocs comparés (`masked` ignore l'air).
pub fn check_regions(
    app: &crate::App,
    ctx: &Context,
    start: &Coordinates,
    end: &Coordinates,
    destination: &Coordinates,
    masked: bool,
) -> Option<i32> {
    check_regions_result(app, ctx, start, end, destination, masked).ok().flatten()
}

/// Variante avec les erreurs Vanilla (`commands.execute.blocks.toobig`).
pub fn check_regions_result(
    app: &crate::App,
    ctx: &Context,
    start: &Coordinates,
    end: &Coordinates,
    destination: &Coordinates,
    masked: bool,
) -> Result<Option<i32>, CommandSyntaxException> {
    let origin = ctx.source_position();
    let (yaw, pitch) = ctx.source_rotation();
    let a = start.resolve_block(origin, yaw, pitch);
    let b = end.resolve_block(origin, yaw, pitch);
    let d = destination.resolve_block(origin, yaw, pitch);
    let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
    let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
    let len = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let volume = (len[0] as i64 + 1) * (len[1] as i64 + 1) * (len[2] as i64 + 1);
    if volume > 32768 {
        let mut message = tr(
            "commands.execute.blocks.toobig",
            "Too many blocks in the specified area (maximum %s, specified %s)",
        )
        .to_string();
        message = message.replacen("%s", "32768", 1);
        message = message.replacen("%s", &volume.to_string(), 1);
        return Err(CommandSyntaxException::simple(message));
    }
    let offset = [d[0] - min[0], d[1] - min[1], d[2] - min[2]];
    let Ok(world) = app.world.lock() else {
        return Ok(None);
    };
    let mut count = 0;
    for z in min[2]..=max[2] {
        for y in min[1]..=max[1] {
            for x in min[0]..=max[0] {
                let src = (x, y, z);
                let dst = (x + offset[0], y + offset[1], z + offset[2]);
                if world.get_chunk(src.0.div_euclid(16), src.2.div_euclid(16)).is_none()
                    || world
                        .get_chunk(dst.0.div_euclid(16), dst.2.div_euclid(16))
                        .is_none()
                {
                    return Err(CommandSyntaxException::simple(tr(
                        "argument.pos.unloaded",
                        "That position is not loaded",
                    )));
                }
                let src_state = world.get_state_world(src.0, src.1, src.2);
                if masked && src_state == 0 {
                    continue;
                }
                let dst_state = world.get_state_world(dst.0, dst.1, dst.2);
                if src_state != dst_state {
                    return Ok(None);
                }
                // `BlockEntity.saveWithoutMetadata()` : `checkRegions` compare
                // aussi les block entities (`getBlockEntity` source non nul ⇒
                // cible non nulle, même type, `saveWithoutMetadata` égal).
                if let Some(src_nbt) = super::commands::block_nbt_in(&world, src) {
                    let Some(dst_nbt) = super::commands::block_nbt_in(&world, dst) else {
                        return Ok(None);
                    };
                    let same_type = src_nbt.get("id").and_then(|t| t.as_str())
                        == dst_nbt.get("id").and_then(|t| t.as_str());
                    if !same_type
                        || strip_block_entity_metadata(&src_nbt)
                            != strip_block_entity_metadata(&dst_nbt)
                    {
                        return Ok(None);
                    }
                }
                count += 1;
            }
        }
    }
    Ok(Some(count))
}

/// `BlockEntity.saveWithoutMetadata()` : retire `id`, `x`, `y`, `z` du
/// `saveWithFullMetadata` du moteur (`block_nbt_in`).
fn strip_block_entity_metadata(tag: &mc_anvil::nbt::Tag) -> mc_anvil::nbt::Tag {
    match tag {
        mc_anvil::nbt::Tag::Compound(entries) => mc_anvil::nbt::Tag::Compound(
            entries
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "id" | "x" | "y" | "z"))
                .cloned()
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Applique un `/execute store` au résultat de la commande finale.
///
/// `ResultConsumer` Brigadier (`ContextChain.runExecutable`) : le callback
/// s'exécute **aussi** quand la commande échoue, avec `(succès = false,
/// résultat = 0)` — `store success` écrit alors 0, `store result` 0.
fn apply_store(
    app: &mut crate::App,
    ctx: &Context,
    store: &StoreKind,
    result: i32,
    success: bool,
) {
    match store {
        StoreKind::Score {
            targets,
            objective,
            result: use_result,
        } => {
            let value = if *use_result {
                result
            } else {
                i32::from(success)
            };
            let target = crate::command::commands::scoreboard_target_pub(app, targets);
            if let Ok(mut world) = app.world.lock() {
                world.scoreboard.set_score(objective, &target, value);
            }
        }
        StoreKind::Data {
            target,
            path,
            dtype,
            scale,
            result: use_result,
        } => {
            let value = if *use_result {
                result
            } else {
                i32::from(success)
            };
            let tag = dtype.tag_of(value, *scale);
            // `storeData` : toute `CommandSyntaxException` est avalée (écriture
            // NBT échouée → silence, comme Vanilla).
            let _ = crate::command::commands::store_nbt_value(app, ctx, target, path, &tag);
        }
        StoreKind::BossBar {
            id,
            max,
            result: use_result,
        } => {
            let value = if *use_result {
                result
            } else {
                i32::from(success)
            };
            // `ExecuteCommand.storeValue(CustomBossEvent)` : `setValue(i)` ou
            // `setMax(i)` ; la barre a déjà été validée avant l'exécution.
            if let Ok(mut world) = app.world.lock() {
                if let Some(bar) = world.custom_bossbars.get_mut(id) {
                    if *max {
                        bar.set_max(value);
                    } else {
                        bar.set_value(value);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {    use super::*;

    /// Petit arbre de test (sans exécuteurs : parse seulement).
    fn test_tree() -> CommandDispatcher {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut d = CommandDispatcher::new();
        let root = d.root();
        let give = d.literal(root, "give");
        let item = d.argument(give, "item", ArgumentType::Item);
        let count = d.argument(
            item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: None,
            },
        );
        let time = d.literal(root, "time");
        let set = d.literal(time, "set");
        d.literal(set, "day");
        d.literal(set, "night");
        let ticks = d.argument(set, "time", ArgumentType::Time { min: None });
        // `/time add <ticks>` : arbre réel (cf. `commands::build`).
        let add = d.literal(time, "add");
        let add_ticks = d.argument(add, "time", ArgumentType::Time { min: None });
        let gamemode = d.literal(root, "gamemode");
        let mode = d.argument(gamemode, "gamemode", ArgumentType::GameMode);
        d.argument(mode, "target", ArgumentType::Entity);
        let tp = d.literal(root, "tp");
        d.argument(tp, "location", ArgumentType::Pos);
        let kill = d.literal(root, "kill");
        d.argument(kill, "target", ArgumentType::Entity);
        let setblock = d.literal(root, "setblock");
        let pos = d.argument(setblock, "pos", ArgumentType::BlockPos);
        d.argument(pos, "block", ArgumentType::Block);
        let _ = (count, ticks, add_ticks);
        d
    }

    fn position_ctx() -> SuggestionCtx {
        SuggestionCtx {
            player_name: "Player".to_string(),
            player_pos: [8.5, 100.0, 8.5],
            player_tags: Vec::new(),
            objectives: Vec::new(),
            bossbars: Vec::new(),
            datapacks_enabled: Vec::new(),
            datapacks_available: Vec::new(),
        }
    }

    #[test]
    fn parse_litteral_et_arguments() {
        let d = test_tree();
        let p = d.parse("give minecraft:stone 3");
        assert!(p.context.command.is_none()); // pas d'exécuteur dans l'arbre de test
        assert_eq!(p.cursor, p.input.len());
        assert_eq!(
            p.context.args.get("item"),
            Some(&ArgValue::Item("stone".into()))
        );
        assert_eq!(p.context.args.get("count"), Some(&ArgValue::Int(3)));
        // Nœuds matchés + étendues (`ParsedCommandNode`).
        assert_eq!(p.context.nodes.len(), 3);
        assert_eq!(p.context.nodes[0].name, "give");
        assert_eq!((p.context.nodes[0].start, p.context.nodes[0].end), (0, 4));
        assert_eq!(p.context.nodes[2].name, "count");
        assert_eq!((p.context.nodes[2].start, p.context.nodes[2].end), (21, 22));
    }

    #[test]
    fn erreur_commande_inconnue() {
        let d = test_tree();
        let p = d.parse("blah");
        assert!(p.cursor < p.input.len());
        assert!(p.errors.len() > 1);
        assert!(p.range_empty());
        // Message et pointeur Vanilla.
        let e = CommandSyntaxException::at(
            "Unknown or incomplete command, see below for error",
            &p.input,
            p.cursor,
        );
        assert_eq!(e.context_parts(), Some((String::new(), "blah".to_string())));
    }

    #[test]
    fn erreur_argument_unique() {
        let d = test_tree();
        let p = d.parse("give blob");
        assert_eq!(p.errors.len(), 1);
        let e = &p.errors[0];
        assert_eq!(e.message, "Unknown item 'blob'");
        // `createWithContext` pointe après le mot lu.
        assert_eq!(e.cursor, Some(9));
        assert_eq!(
            e.context_parts(),
            Some(("give blob".to_string(), String::new()))
        );
    }

    #[test]
    fn erreur_litteral_et_donnees_residuelles() {
        let d = test_tree();
        // Littéral incorrect : message Vanilla (`argument.literal.incorrect`),
        // une exception par enfant du nœud courant.
        let p = d.parse("gve");
        assert_eq!(p.errors.len(), 6, "une exception par littéral racine");
        assert!(p
            .errors
            .iter()
            .all(|e| e.message.starts_with("Expected literal ")));
        assert!(p
            .errors
            .iter()
            .any(|e| e.message == "Expected literal give" && e.cursor == Some(0)));

        // `LiteralCommandNode.parse` (Brigadier) : le littéral doit être suivi
        // d'un espace ou de la fin de l'entrée ; « foo,bar » ne matche donc
        // pas le littéral `foo` (contrairement à un argument de mot).
        let mut single = CommandDispatcher::new();
        let root = single.root();
        single.literal(root, "foo");
        let p = single.parse("foo,bar");
        assert_eq!(p.errors.len(), 1);
        assert_eq!(p.errors[0].message, "Expected literal foo");
        assert_eq!(p.errors[0].cursor, Some(0));

        // Littéraux hors `readUnquotedString` (`*` de `/recipe … *`, `=` de
        // `/execute if score`) acceptés par la comparaison brute Brigadier.
        let mut star = CommandDispatcher::new();
        let root = star.root();
        let lit = star.literal(root, "foo");
        let all = star.literal(lit, "*");
        star.executes(all, |_app, _ctx| Ok(1));
        let ok = star.parse("foo *");
        assert!(ok.errors.is_empty(), "{:?}", ok.errors);
        assert!(ok.cursor >= "foo *".len());

        // Données après un argument sans espace : `command.expected.separator`.
        let mut word = CommandDispatcher::new();
        let root = word.root();
        let lit = word.literal(root, "foo");
        let arg = word.argument(lit, "arg", super::super::types::ArgumentType::Word);
        word.executes(arg, |_app, _ctx| Ok(1));
        let p = word.parse("foo bar,baz");
        assert_eq!(p.errors.len(), 1);
        assert_eq!(
            p.errors[0].message,
            "Expected whitespace to end one argument, but found trailing data"
        );
    }

    #[test]
    fn erreur_pointeur_ici() {
        let e = CommandSyntaxException::at(
            "Unknown or incomplete command, see below for error",
            "time xyz",
            5,
        );
        let (prefix, rest) = e.context_parts().unwrap();
        assert_eq!(prefix, "time ");
        assert_eq!(rest, "xyz");
        // > 10 caractères avant le curseur : « ... ».
        let e = CommandSyntaxException::at("oops", "abcdefghijklmnop", 14);
        let (prefix, rest) = e.context_parts().unwrap();
        assert_eq!(prefix, "...efghijklmn");
        assert_eq!(rest, "op");
    }

    #[test]
    fn parse_partiel_et_suggestions() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        // Littéral complet sans espace : Vanilla ne propose pas le mot identique.
        let (start, cands) = d.suggestions("/time", &ctx);
        assert_eq!(start, 1);
        assert!(cands.is_empty());

        // Espace après le littéral → enfants (littéraux + arguments).
        let (start, cands) = d.suggestions("/time ", &ctx);
        assert_eq!(start, 6);
        assert_eq!(cands, vec!["add".to_string(), "set".to_string()]);

        // Préfixe partiel.
        let (start, cands) = d.suggestions("/time se", &ctx);
        assert_eq!(start, 6);
        assert_eq!(cands, vec!["set".to_string()]);
        // Aucun candidat.
        let (_, cands) = d.suggestions("/time zz", &ctx);
        assert!(cands.is_empty());
    }

    #[test]
    fn suggestions_insensibles_a_la_casse() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        // La casse du restant est ignorée (`getRemainingLowerCase`).
        let (_, cands) = d.suggestions("/gamemode CR", &ctx);
        assert_eq!(cands, vec!["creative".to_string()]);
        // Le littéral tapé en majuscules est proposé en minuscules.
        let (start, cands) = d.suggestions("/GAMEMODE", &ctx);
        assert_eq!(start, 1);
        assert_eq!(cands, vec!["gamemode".to_string()]);
    }

    #[test]
    fn suggestions_gamemode_et_alias() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        // Restant vide : uniquement les 4 noms complets (Vanilla).
        let (_, cands) = d.suggestions("/gamemode ", &ctx);
        assert_eq!(
            cands,
            vec![
                "adventure".to_string(),
                "creative".to_string(),
                "spectator".to_string(),
                "survival".to_string()
            ]
        );
        // Préfixe : alias historiques proposés en complément.
        let (_, cands) = d.suggestions("/gamemode s", &ctx);
        assert_eq!(
            cands,
            vec![
                "sp".to_string(),
                "spectator".to_string(),
                "survival".to_string()
            ]
        );
    }

    #[test]
    fn suggestions_items_tags_et_namespaces() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        // Restant vide : items + tags `#minecraft:…` (ElementSuggestionType.ALL).
        let (_, cands) = d.suggestions("/give ", &ctx);
        assert!(cands.contains(&"minecraft:stone".to_string()), "{cands:?}");
        assert!(
            cands.contains(&"#minecraft:planks".to_string()),
            "{cands:?}"
        );

        // Préfixe `#` : uniquement les tags (le reste est filtré par
        // `matchesSubStr` sur le chemin, aux débuts de segment `_`).
        let (_, cands) = d.suggestions("/give #minecraft:pl", &ctx);
        assert!(
            cands.contains(&"#minecraft:planks".to_string()),
            "{cands:?}"
        );
        assert!(cands.iter().all(|c| c.starts_with('#')), "{cands:?}");
        let (_, cands) = d.suggestions("/give #oak", &ctx);
        assert!(
            cands.contains(&"#minecraft:oak_logs".to_string()),
            "{cands:?}"
        );
        // Un préfixe sans `#` ne propose pas de tags (Vanilla).
        let (_, cands) = d.suggestions("/give oak", &ctx);
        assert!(cands.iter().all(|c| !c.starts_with('#')), "{cands:?}");
        assert!(
            cands.contains(&"minecraft:oak_log".to_string()),
            "{cands:?}"
        );

        // Namespace seul : tout `minecraft:` (`filterResources` : namespace ou
        // chemin pour `minecraft`).
        let (_, cands) = d.suggestions("/give mine", &ctx);
        assert!(!cands.is_empty());
        assert!(
            cands.iter().all(|c| c.starts_with("minecraft:")),
            "{cands:?}"
        );
        assert!(cands.contains(&"minecraft:stone".to_string()), "{cands:?}");

        // Nom complet : `matchesSubStr` sur la chaîne entière.
        let (_, cands) = d.suggestions("/give minecraft:sto", &ctx);
        assert!(cands.contains(&"minecraft:stone".to_string()), "{cands:?}");
        assert!(
            cands.iter().all(|c| c.starts_with("minecraft:sto")),
            "{cands:?}"
        );

        // Tags de blocs : uniquement ceux dont les items sont des blocs.
        let (_, cands) = d.suggestions("/setblock 1 2 3 #", &ctx);
        assert!(
            cands.contains(&"#minecraft:planks".to_string()),
            "{cands:?}"
        );
        assert!(
            !cands.contains(&"#minecraft:arrows".to_string()),
            "tag d'items purs écarté"
        );
    }

    #[test]
    fn suggestions_coordonnees() {
        let d = test_tree();
        let ctx = position_ctx();
        // Vec3 : décimales `%.2f` de la source.
        let (start, cands) = d.suggestions("/tp ", &ctx);
        assert_eq!(start, 4);
        assert_eq!(
            cands,
            vec![
                "8.50".to_string(),
                "8.50 100.00".to_string(),
                "8.50 100.00 8.50".to_string()
            ]
        );
        // `~` : continuation (coordonnées absolues).
        let (_, cands) = d.suggestions("/tp ~", &ctx);
        assert_eq!(
            cands,
            vec!["~ 100.00".to_string(), "~ 100.00 8.50".to_string()]
        );
        let (_, cands) = d.suggestions("/tp ~ ~", &ctx);
        assert_eq!(cands, vec!["~ ~ 8.50".to_string()]);
        let (_, cands) = d.suggestions("/tp 8", &ctx);
        assert_eq!(
            cands,
            vec!["8 100.00".to_string(), "8 100.00 8.50".to_string()]
        );
        // `^` : repère local.
        let (_, cands) = d.suggestions("/tp ^", &ctx);
        assert_eq!(cands, vec!["^ ^".to_string(), "^ ^ ^".to_string()]);
        let (_, cands) = d.suggestions("/tp ^1 ^", &ctx);
        assert_eq!(cands, vec!["^1 ^ ^".to_string()]);
        // Position de bloc : entiers (`BlockPosArgument`).
        let (_, cands) = d.suggestions("/setblock ", &ctx);
        assert_eq!(
            cands,
            vec!["8".to_string(), "8 100".to_string(), "8 100 8".to_string()]
        );
        let (_, cands) = d.suggestions("/setblock 1", &ctx);
        assert_eq!(cands, vec!["1 100".to_string(), "1 100 8".to_string()]);
    }

    #[test]
    fn suggestions_completion_en_place_du_token() {
        // Le curseur est dans le token courant : le parent est le nœud
        // précédent et le restant couvre le token (findSuggestionContext).
        let d = test_tree();
        let ctx = position_ctx();
        let (start, cands) = d.suggestions("/kill Pl", &ctx);
        assert_eq!(start, 6);
        assert_eq!(cands, vec!["Player".to_string()]);

        // Entrée finissant par un espace : restant vide.
        let (start, cands) = d.suggestions("/kill ", &ctx);
        assert_eq!(start, 6);
        assert_eq!(cands, vec!["Player".to_string()]);
    }

    #[test]
    fn completions_intervalle_et_prefixe_commun() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        let completion = d.completions("/gamemode ", &ctx);
        assert_eq!(completion.range(), (10, 10));
        assert_eq!(completion.candidates.len(), 4);
        assert_eq!(completion.common_prefix(), "");
        assert_eq!(completion.apply_common_prefix("/gamemode "), "/gamemode ");
        assert_eq!(
            completion.apply_candidate("/gamemode ", 0).unwrap(),
            "/gamemode adventure"
        );

        // Un seul candidat : le préfixe commun est le candidat complet.
        let completion = d.completions("/gamemode sp", &ctx);
        assert_eq!(completion.range(), (10, 12));
        assert_eq!(completion.candidates, vec!["spectator".to_string()]);
        assert_eq!(completion.common_prefix(), "spectator");
        assert_eq!(
            completion.apply_common_prefix("/gamemode sp"),
            "/gamemode spectator"
        );

        // L'intervalle commence après le `/` éventuel.
        let completion = d.completions("/time se", &ctx);
        assert_eq!(completion.range(), (6, 8));
        assert_eq!(completion.candidates, vec!["set".to_string()]);
        assert_eq!(completion.apply_common_prefix("/time se"), "/time set");
        let completion = d.completions("time se", &ctx);
        assert_eq!(completion.range(), (5, 7));
    }

    #[test]
    fn tab_completer_cycle_vanilla() {
        let d = test_tree();
        let ctx = SuggestionCtx::default();
        let mut completer = TabCompleter::new();

        // 1er Tab : préfixe commun (vide ici) ; les 4 candidats sont listés.
        let (input, completion) = completer.tab(&d, "/gamemode ", &ctx);
        assert_eq!(input, "/gamemode ");
        assert_eq!(completion.candidates.len(), 4);

        // Tabs suivants : cycle sur les candidats, dans l'ordre trié.
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode adventure");
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode creative");
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode spectator");
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode survival");
        // Boucle.
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode adventure");

        // Une saisie modifiée repart d'une nouvelle complétion.
        let (input, completion) = completer.tab(&d, "/gamemode cr", &ctx);
        assert_eq!(input, "/gamemode creative");
        assert_eq!(completion.candidates, vec!["creative".to_string()]);
        let (input, _) = completer.tab(&d, &input, &ctx);
        assert_eq!(input, "/gamemode creative");

        // Aucun candidat : entrée inchangée.
        let (input, completion) = completer.tab(&d, "/gamemode zzz", &ctx);
        assert_eq!(input, "/gamemode zzz");
        assert!(completion.candidates.is_empty());
        completer.reset();
    }

    #[test]
    fn smart_usage_give_et_time() {
        let d = test_tree();
        let root = d.root();
        let usages = d.smart_usage(root);
        // Arbre de test sans exécuteurs : rien n'est optionnel.
        assert!(
            usages.contains(&"give <item> <count>".to_string()),
            "{usages:?}"
        );
        // Deux branches `time` (set/add) : usage compressé `(set|add)`.
        assert!(usages.contains(&"time (set|add)".to_string()), "{usages:?}");
    }
}
