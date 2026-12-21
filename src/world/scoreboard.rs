// world/scoreboard.rs - Système de scoreboard Vanilla
//
// Gère les objectifs, les scores des joueurs et entités, et l'affichage
// (list, sidebar, below_name). Les commandes `/scoreboard` et `/team`
// remplissent ce registre (voir `command::commands`) ; l'affichage à l'écran
// reste à câbler.
//
// Équipes : `Team` porte `collision_rule` (`Team.CollisionRule` 1.20.1 :
// `always`, `never`, `pushOtherTeams`, `pushOwnTeam`), sérialisée en NBT
// `ScoreboardSaveData` (`CollisionRule`) et en JSON. `EntitySelector.pushableBy`
// est porté par [`collision_rule_allows_push`]. Champs d'équipe non modélisés
// ici (friendlyFire, seeFriendlyInvisibles, visibilités de pseudo/mort) :
// absents de `Team`, donc non sérialisés.

use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ScoreboardCriterion {
    #[default]
    Dummy,
    Trigger,
    DeathCount,
    PlayerKillCount,
    TotalKillCount,
    Health,
    Food,
    Air,
    Armor,
    Xp,
    Level,
    TeamKill(String),
    KilledByTeam(String),
}

impl ScoreboardCriterion {
    /// Critère Vanilla depuis son nom (`ScoreboardCriterion.create`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "dummy" => Some(Self::Dummy),
            "trigger" => Some(Self::Trigger),
            "deathCount" => Some(Self::DeathCount),
            "playerKillCount" => Some(Self::PlayerKillCount),
            "totalKillCount" => Some(Self::TotalKillCount),
            "health" => Some(Self::Health),
            "food" => Some(Self::Food),
            "air" => Some(Self::Air),
            "armor" => Some(Self::Armor),
            "xp" => Some(Self::Xp),
            "level" => Some(Self::Level),
            other => other
                .strip_prefix("teamkill.")
                .map(|team| Self::TeamKill(team.to_string()))
                .or_else(|| {
                    other
                        .strip_prefix("killedByTeam.")
                        .map(|team| Self::KilledByTeam(team.to_string()))
                }),
        }
    }

    /// Nom Vanilla du critère (aller-retour avec [`Self::from_name`]).
    pub fn name(&self) -> String {
        match self {
            Self::Dummy => "dummy".to_string(),
            Self::Trigger => "trigger".to_string(),
            Self::DeathCount => "deathCount".to_string(),
            Self::PlayerKillCount => "playerKillCount".to_string(),
            Self::TotalKillCount => "totalKillCount".to_string(),
            Self::Health => "health".to_string(),
            Self::Food => "food".to_string(),
            Self::Air => "air".to_string(),
            Self::Armor => "armor".to_string(),
            Self::Xp => "xp".to_string(),
            Self::Level => "level".to_string(),
            Self::TeamKill(color) => format!("teamkill.{color}"),
            Self::KilledByTeam(color) => format!("killedByTeam.{color}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum DisplaySlot {
    #[default]
    List,
    Sidebar,
    BelowName,
    SidebarTeam(String),
}

impl DisplaySlot {
    /// Emplacement Vanilla (`sidebar.team.<couleur>` inclus).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "list" => Some(Self::List),
            "sidebar" => Some(Self::Sidebar),
            "below_name" | "belowName" => Some(Self::BelowName),
            other => other
                .strip_prefix("sidebar.team.")
                .map(|team| Self::SidebarTeam(team.to_string())),
        }
    }

    /// Nom Vanilla de l'emplacement.
    pub fn name(&self) -> String {
        match self {
            Self::List => "list".to_string(),
            Self::Sidebar => "sidebar".to_string(),
            Self::BelowName => "below_name".to_string(),
            Self::SidebarTeam(team) => format!("sidebar.team.{team}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScoreboardObjective {
    pub name: String,
    pub criterion: ScoreboardCriterion,
    pub display_name: String,
    pub scores: HashMap<String, i32>, // joueur/entité -> score
}

impl ScoreboardObjective {
    /// Scores triés : décroissants puis par nom (ordre d'affichage sidebar).
    pub fn sorted_scores(&self) -> Vec<(String, i32)> {
        let ordered: BTreeMap<&String, i32> = self
            .scores
            .iter()
            .map(|(name, score)| (name, *score))
            .collect();
        let mut scores: Vec<(String, i32)> = ordered
            .into_iter()
            .map(|(name, score)| (name.clone(), score))
            .collect();
        scores.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scores
    }
}

/// `Team.CollisionRule` (1.20.1) : règles de poussée entre entités.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionRule {
    /// `ALWAYS("always", 0)` — défaut.
    #[default]
    Always,
    Never,
    PushOtherTeams,
    PushOwnTeam,
}

impl CollisionRule {
    /// `Team.CollisionRule.byName` (noms camelCase Vanilla).
    pub fn by_name(name: &str) -> Option<Self> {
        match name {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "pushOtherTeams" => Some(Self::PushOtherTeams),
            "pushOwnTeam" => Some(Self::PushOwnTeam),
            _ => None,
        }
    }

    /// Nom Vanilla (`Team.CollisionRule.name`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Never => "never",
            Self::PushOtherTeams => "pushOtherTeams",
            Self::PushOwnTeam => "pushOwnTeam",
        }
    }

    /// `Team.CollisionRule.id` (`0..=3`).
    pub fn id(self) -> u8 {
        match self {
            Self::Always => 0,
            Self::Never => 1,
            Self::PushOtherTeams => 2,
            Self::PushOwnTeam => 3,
        }
    }

    /// Clé de traduction du nom affiché (`team.collision.<name>`).
    pub fn translation_key(self) -> String {
        format!("team.collision.{}", self.name())
    }

    /// Nom affiché traduit (`CollisionRule.getDisplayName`), repli anglais.
    pub fn display_name(self) -> String {
        let key = self.translation_key();
        let translated = crate::minecraft_data::lang(&key);
        if !translated.is_empty() {
            return translated.to_string();
        }
        match self {
            Self::Always => "Always",
            Self::Never => "Never",
            Self::PushOtherTeams => "Push other teams",
            Self::PushOwnTeam => "Push own team",
        }
        .to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Team {
    pub name: String,
    pub display_name: String,
    pub prefix: String,
    pub suffix: String,
    pub color: String,
    pub members: Vec<String>,
    /// `PlayerTeam.collisionRule` (`getCollisionRule`, défaut `ALWAYS`).
    pub collision_rule: CollisionRule,
}

impl Team {
    /// `Team.isAlliedTo(@Nullable Team)` : vrai seulement si `other` est la
    /// même équipe (`this == other` en Java ; ici même nom d'équipe, unique
    /// dans le registre `Scoreboard.teams`).
    pub fn is_allied_to(&self, other: Option<&Team>) -> bool {
        other.is_some_and(|team| self.name == team.name)
    }

    /// `PlayerTeam.getFormattedDisplayName` en texte brut (`[displayName]`).
    pub fn formatted_display_name(&self) -> String {
        format!("[{}]", self.display_name)
    }

    /// `ScoreboardSaveData.saveTeams` (champs modélisés) : `Name`,
    /// `DisplayName` (composant JSON), `TeamColor` (si coloré),
    /// `MemberNamePrefix`/`MemberNameSuffix`, `CollisionRule` (nom Vanilla)
    /// et `Players` (liste de chaînes).
    pub fn to_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        let mut tag = Tag::Compound(Vec::new());
        tag.set("Name", Tag::String(self.name.clone()));
        tag.set(
            "DisplayName",
            Tag::String(crate::minecraft_data::component_json_text(
                &self.display_name,
            )),
        );
        if !self.color.is_empty() && self.color != "reset" {
            tag.set("TeamColor", Tag::String(self.color.clone()));
        }
        tag.set(
            "MemberNamePrefix",
            Tag::String(crate::minecraft_data::component_json_text(&self.prefix)),
        );
        tag.set(
            "MemberNameSuffix",
            Tag::String(crate::minecraft_data::component_json_text(&self.suffix)),
        );
        tag.set(
            "CollisionRule",
            Tag::String(self.collision_rule.name().to_string()),
        );
        let players = self
            .members
            .iter()
            .map(|member| Tag::String(member.clone()))
            .collect();
        tag.set(
            "Players",
            Tag::List {
                elem_type: 8, // String
                items: players,
            },
        );
        tag
    }

    /// Relit une équipe de `ScoreboardSaveData.loadTeams` : `Name` requis ;
    /// `CollisionRule` inconnu ou absent retombe sur `ALWAYS`, comme
    /// `CollisionRule.byName == null` (champ non modifié, défaut du
    /// constructeur `PlayerTeam`).
    pub fn from_nbt(tag: &mc_anvil::nbt::Tag) -> Option<Self> {
        use mc_anvil::nbt::Tag;
        let fields = tag.as_compound()?;
        let field = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let name = field("Name").and_then(Tag::as_str)?;
        if name.is_empty() {
            return None;
        }
        let component = |key: &str| {
            field(key)
                .and_then(Tag::as_str)
                .map(crate::minecraft_data::component_plain_text)
        };
        let display_name = component("DisplayName")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.to_string());
        let prefix = component("MemberNamePrefix").unwrap_or_default();
        let suffix = component("MemberNameSuffix").unwrap_or_default();
        // `PlayerTeam.color` est `ChatFormatting.RESET` par défaut ; un
        // `TeamColor` absent laisse la chaîne vide.
        let color = field("TeamColor")
            .and_then(Tag::as_str)
            .unwrap_or("")
            .to_string();
        let collision_rule = field("CollisionRule")
            .and_then(Tag::as_str)
            .and_then(CollisionRule::by_name)
            .unwrap_or_default();
        let mut members = Vec::new();
        if let Some(Tag::List { items, .. }) = field("Players") {
            for item in items {
                if let Some(member) = item.as_str() {
                    if !member.is_empty() {
                        members.push(member.to_string());
                    }
                }
            }
        }
        Some(Team {
            name: name.to_string(),
            display_name,
            prefix,
            suffix,
            color,
            members,
            collision_rule,
        })
    }

    /// Forme JSON (sérialisation native des équipes) : mêmes champs que le
    /// NBT, `collision_rule` sous son nom Vanilla.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "display_name": self.display_name,
            "prefix": self.prefix,
            "suffix": self.suffix,
            "color": self.color,
            "collision_rule": self.collision_rule.name(),
            "members": self.members,
        })
    }

    /// Relit la forme JSON de [`Team::to_json`] (tolérante : champs absents
    /// aux valeurs par défaut, `name` requis).
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let obj = value.as_object()?;
        let name = obj.get("name")?.as_str()?;
        if name.is_empty() {
            return None;
        }
        let string = |key: &str| {
            obj.get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let display_name = obj
            .get("display_name")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(name)
            .to_string();
        let collision_rule = obj
            .get("collision_rule")
            .and_then(serde_json::Value::as_str)
            .and_then(CollisionRule::by_name)
            .unwrap_or_default();
        let members = obj
            .get("members")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().filter(|s| !s.is_empty()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(Team {
            name: name.to_string(),
            display_name,
            prefix: string("prefix"),
            suffix: string("suffix"),
            color: string("color"),
            members,
            collision_rule,
        })
    }
}

/// `EntitySelector.pushableBy` (partie équipes, 1.20.1) : décide si une
/// entité poussable de l'équipe `other_team` est poussable par une entité de
/// l'équipe `pusher_team`, d'après les `Team.CollisionRule` des deux camps.
///
/// Reproduit exactement :
///   - règle du poussant `NEVER` → jamais poussable ; règle du poussé
///     `NEVER` → jamais poussable ;
///   - `PUSH_OWN_TEAM` d'un des deux camps et alliés (`isAlliedTo`) → non ;
///   - `PUSH_OTHER_TEAMS` d'un des deux camps et non alliés → non ;
///   - sinon poussable (défaut `ALWAYS`, équipes absentes = `ALWAYS`).
pub fn collision_rule_allows_push(pusher_team: Option<&Team>, other_team: Option<&Team>) -> bool {
    let rule = pusher_team.map_or(CollisionRule::Always, |team| team.collision_rule);
    if rule == CollisionRule::Never {
        return false;
    }
    let other_rule = other_team.map_or(CollisionRule::Always, |team| team.collision_rule);
    if other_rule == CollisionRule::Never {
        return false;
    }
    let allied = pusher_team.is_some_and(|team| team.is_allied_to(other_team));
    if (rule == CollisionRule::PushOwnTeam || other_rule == CollisionRule::PushOwnTeam)
        && allied
    {
        return false;
    }
    (rule != CollisionRule::PushOtherTeams && other_rule != CollisionRule::PushOtherTeams)
        || allied
}

#[derive(Debug, Clone, Default)]
pub struct Scoreboard {
    pub objectives: HashMap<String, ScoreboardObjective>,
    /// Quel objectif est affiché dans chaque emplacement d'affichage
    pub display: HashMap<DisplaySlot, String>,
    /// Équipes (pour les couleurs, préfixes, suffixes)
    pub teams: HashMap<String, Team>,
}

impl Scoreboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Crée un objectif. Faux si le nom est déjà utilisé (Vanilla).
    pub fn add_objective(
        &mut self,
        name: &str,
        criterion: ScoreboardCriterion,
        display_name: &str,
    ) -> bool {
        if self.objectives.contains_key(name) {
            return false;
        }
        self.objectives.insert(
            name.to_string(),
            ScoreboardObjective {
                name: name.to_string(),
                criterion,
                display_name: display_name.to_string(),
                scores: HashMap::new(),
            },
        );
        true
    }

    /// Retire un objectif et ses scores. Faux s'il n'existe pas.
    pub fn remove_objective(&mut self, name: &str) -> bool {
        let removed = self.objectives.remove(name).is_some();
        if removed {
            // Vanilla retire aussi l'objectif des emplacements d'affichage.
            self.display.retain(|_, objective| objective != name);
        }
        removed
    }

    pub fn objective(&self, name: &str) -> Option<&ScoreboardObjective> {
        self.objectives.get(name)
    }

    /// Objectifs triés par nom (sortie de `/scoreboard objectives list`).
    pub fn objective_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.objectives.keys().cloned().collect();
        names.sort();
        names
    }

    /// Fixe un score. Faux si l'objectif n'existe pas.
    pub fn set_score(&mut self, objective: &str, entity: &str, score: i32) -> bool {
        match self.objectives.get_mut(objective) {
            Some(obj) => {
                obj.scores.insert(entity.to_string(), score);
                true
            }
            None => false,
        }
    }

    /// Ajoute `delta` au score (créé à 0 s'il manque). `None` sans objectif.
    pub fn add_score(&mut self, objective: &str, entity: &str, delta: i32) -> Option<i32> {
        let obj = self.objectives.get_mut(objective)?;
        let score = obj.scores.entry(entity.to_string()).or_insert(0);
        *score = score.saturating_add(delta);
        Some(*score)
    }

    /// Retire `delta` au score (plancher Vanilla à … pas de plancher, `-i32::MAX`
    /// reste borné par `saturating_sub`). `None` sans objectif.
    pub fn remove_score(&mut self, objective: &str, entity: &str, delta: i32) -> Option<i32> {
        let obj = self.objectives.get_mut(objective)?;
        let score = obj.scores.entry(entity.to_string()).or_insert(0);
        *score = score.saturating_sub(delta);
        Some(*score)
    }

    pub fn get_score(&self, objective: &str, entity: &str) -> Option<i32> {
        self.objectives
            .get(objective)
            .and_then(|o| o.scores.get(entity).copied())
    }

    /// Retire la ligne d'un objectif pour une entité. Faux si absente.
    pub fn reset_score(&mut self, objective: &str, entity: &str) -> bool {
        self.objectives
            .get_mut(objective)
            .map(|obj| obj.scores.remove(entity).is_some())
            .unwrap_or(false)
    }

    /// Retire toutes les lignes d'une entité (`players reset <target>`).
    pub fn reset_entity(&mut self, entity: &str) -> usize {
        let mut removed = 0;
        for obj in self.objectives.values_mut() {
            if obj.scores.remove(entity).is_some() {
                removed += 1;
            }
        }
        removed
    }

    /// Objectifs où l'entité a un score, triés par nom.
    pub fn objectives_with_score(&self, entity: &str) -> Vec<(String, i32)> {
        let mut out: Vec<(String, i32)> = self
            .objectives
            .values()
            .filter_map(|obj| {
                obj.scores
                    .get(entity)
                    .map(|score| (obj.name.clone(), *score))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    pub fn set_display(&mut self, slot: DisplaySlot, objective: String) {
        self.display.insert(slot, objective);
    }

    pub fn display_objective(&self, slot: &DisplaySlot) -> Option<&str> {
        self.display.get(slot).map(String::as_str)
    }

    /// `setdisplay <slot>` sans objectif : vide l'emplacement.
    pub fn clear_display(&mut self, slot: &DisplaySlot) {
        self.display.remove(slot);
    }

    pub fn add_team(&mut self, team: Team) {
        self.teams.insert(team.name.clone(), team);
    }

    /// `Scoreboard.getPlayerTeam(name)`.
    pub fn team(&self, name: &str) -> Option<&Team> {
        self.teams.get(name)
    }

    pub fn team_mut(&mut self, name: &str) -> Option<&mut Team> {
        self.teams.get_mut(name)
    }

    /// `Scoreboard.getPlayersTeam(scoreboardName)`.
    pub fn player_team(&self, member: &str) -> Option<&Team> {
        self.teams
            .values()
            .find(|team| team.members.iter().any(|m| m == member))
    }

    /// `Scoreboard.removePlayerTeam(team)`.
    pub fn remove_team(&mut self, name: &str) -> Option<Team> {
        self.teams.remove(name)
    }

    /// `Scoreboard.addPlayerToTeam(member, team)` : retire d'abord le membre
    /// de toute autre équipe, puis l'ajoute (`teamsByPlayer`).
    pub fn add_player_to_team(&mut self, member: &str, team: &str) -> bool {
        if !self.teams.contains_key(team) {
            return false;
        }
        for (name, other) in self.teams.iter_mut() {
            if name != team {
                other.members.retain(|m| m != member);
            }
        }
        let target = self.teams.get_mut(team).expect("équipe vérifiée");
        if !target.members.iter().any(|m| m == member) {
            target.members.push(member.to_string());
        }
        true
    }

    /// `Scoreboard.removePlayerFromTeam(member)` : retire le membre de son
    /// équipe courante. Faux si le membre n'appartient à aucune équipe.
    pub fn remove_player_from_team(&mut self, member: &str) -> bool {
        let mut removed = false;
        for team in self.teams.values_mut() {
            let before = team.members.len();
            team.members.retain(|m| m != member);
            removed |= team.members.len() != before;
        }
        removed
    }

    /// `Entity.isAlliedTo(other)` via `Scoreboard.getPlayersTeam` +
    /// `Team.isAlliedTo` : vrai seulement si les deux membres appartiennent à
    /// une même équipe.
    pub fn members_allied(&self, member_a: &str, member_b: &str) -> bool {
        match (self.player_team(member_a), self.player_team(member_b)) {
            (Some(a), Some(b)) => a.is_allied_to(Some(b)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criteres_aller_retour() {
        for name in [
            "dummy",
            "trigger",
            "deathCount",
            "playerKillCount",
            "totalKillCount",
            "health",
            "food",
            "air",
            "armor",
            "xp",
            "level",
            "teamkill.red",
            "killedByTeam.blue",
        ] {
            let criterion = ScoreboardCriterion::from_name(name).expect("critère connu");
            assert_eq!(criterion.name(), name);
        }
        assert_eq!(ScoreboardCriterion::from_name("unknown"), None);
    }

    #[test]
    fn emplacements_aller_retour() {
        for name in ["list", "sidebar", "below_name", "sidebar.team.gold"] {
            let slot = DisplaySlot::from_name(name).expect("emplacement connu");
            assert_eq!(slot.name(), name);
        }
        assert_eq!(DisplaySlot::from_name("nowhere"), None);
    }

    #[test]
    fn objectifs_et_scores() {
        let mut board = Scoreboard::new();
        assert!(board.add_objective("deaths", ScoreboardCriterion::DeathCount, "Deaths"));
        assert!(!board.add_objective("deaths", ScoreboardCriterion::Dummy, "x"));

        assert!(board.set_score("deaths", "@p", 3));
        assert_eq!(board.add_score("deaths", "@p", 4), Some(7));
        assert_eq!(board.add_score("deaths", "Bob", 2), Some(2));
        assert_eq!(board.remove_score("deaths", "@p", 10), Some(-3));
        assert_eq!(board.get_score("deaths", "@p"), Some(-3));
        assert!(!board.set_score("missing", "@p", 1));
        assert_eq!(board.get_score("missing", "@p"), None);

        assert_eq!(
            board.objectives_with_score("@p"),
            vec![("deaths".to_string(), -3)]
        );
        assert_eq!(board.reset_entity("Bob"), 1);
        assert_eq!(board.reset_score("deaths", "@p"), true);
        assert_eq!(board.reset_score("deaths", "@p"), false);

        board.set_display(DisplaySlot::Sidebar, "deaths".to_string());
        assert_eq!(
            board.display_objective(&DisplaySlot::Sidebar),
            Some("deaths")
        );
        assert!(board.remove_objective("deaths"));
        assert_eq!(board.display_objective(&DisplaySlot::Sidebar), None);
        assert!(!board.remove_objective("deaths"));
    }

    #[test]
    fn collision_rule_parsing_et_ids() {
        for (name, rule, id) in [
            ("always", CollisionRule::Always, 0),
            ("never", CollisionRule::Never, 1),
            ("pushOtherTeams", CollisionRule::PushOtherTeams, 2),
            ("pushOwnTeam", CollisionRule::PushOwnTeam, 3),
        ] {
            assert_eq!(CollisionRule::by_name(name), Some(rule));
            assert_eq!(rule.name(), name);
            assert_eq!(rule.id(), id);
        }
        assert_eq!(CollisionRule::by_name("PushOwnTeam"), None);
        assert_eq!(CollisionRule::by_name(""), None);
        assert_eq!(CollisionRule::default(), CollisionRule::Always);
        assert_eq!(Team::default().collision_rule, CollisionRule::Always);
    }

    #[test]
    fn team_is_allied_to_et_membres() {
        let mut board = Scoreboard::new();
        let mut blue = Team {
            name: "blue".to_string(),
            display_name: "Blue".to_string(),
            ..Default::default()
        };
        assert!(!blue.is_allied_to(None));
        blue.members.push("Player".to_string());
        board.add_team(blue);
        board.add_team(Team {
            name: "red".to_string(),
            display_name: "Red".to_string(),
            members: vec!["Alex".to_string()],
            ..Default::default()
        });
        let blue_ref = board.team("blue").unwrap();
        let red_ref = board.team("red").unwrap();
        assert!(blue_ref.is_allied_to(Some(blue_ref)));
        assert!(!blue_ref.is_allied_to(Some(red_ref)));
        assert!(board.members_allied("Player", "Player"));
        assert!(!board.members_allied("Player", "Alex"));
        assert!(!board.members_allied("Player", "inconnu"));
        assert!(!board.members_allied("inconnu", "inconnu"));

        // `addPlayerToTeam` retire d'abord d'une éventuelle autre équipe.
        assert!(board.add_player_to_team("Player", "red"));
        assert!(board.team("blue").unwrap().members.is_empty());
        assert_eq!(board.team("red").unwrap().members, vec!["Alex", "Player"]);
        assert!(board.members_allied("Player", "Alex"));
        assert!(!board.add_player_to_team("Player", "absente"));
        assert!(board.remove_player_from_team("Player"));
        assert!(!board.remove_player_from_team("Player"));
        assert!(board.remove_team("red").is_some());
        assert!(board.remove_team("red").is_none());
    }

    #[test]
    fn team_nbt_et_json_aller_retour() {
        let team = Team {
            name: "bleu".to_string(),
            display_name: "Équipe bleue".to_string(),
            prefix: "B".to_string(),
            suffix: "S".to_string(),
            color: "blue".to_string(),
            members: vec!["Player".to_string(), "Alex".to_string()],
            collision_rule: CollisionRule::PushOwnTeam,
        };
        let nbt = team.to_nbt();
        // Clés Java `ScoreboardSaveData.saveTeams`.
        assert_eq!(
            nbt.get("CollisionRule").and_then(|t| t.as_str()),
            Some("pushOwnTeam")
        );
        assert_eq!(nbt.get("TeamColor").and_then(|t| t.as_str()), Some("blue"));
        let back = Team::from_nbt(&nbt).expect("équipe relue");
        assert_eq!(back, team);
        // JSON aller-retour.
        let json = team.to_json();
        assert_eq!(json["collision_rule"], "pushOwnTeam");
        assert_eq!(Team::from_json(&json), Some(team));

        // `CollisionRule` inconnu/absent → défaut `ALWAYS` (byName == null).
        let unknown = mc_anvil::nbt::Tag::Compound(vec![
            (
                "Name".to_string(),
                mc_anvil::nbt::Tag::String("t".to_string()),
            ),
            (
                "CollisionRule".to_string(),
                mc_anvil::nbt::Tag::String("bogus".to_string()),
            ),
        ]);
        assert_eq!(
            Team::from_nbt(&unknown).unwrap().collision_rule,
            CollisionRule::Always
        );
        // Sans couleur (`ChatFormatting.RESET` == chaîne vide) : clé absente.
        let plain = Team {
            name: "t".to_string(),
            display_name: "t".to_string(),
            collision_rule: CollisionRule::Never,
            ..Default::default()
        };
        let plain_nbt = plain.to_nbt();
        assert!(plain_nbt.get("TeamColor").is_none());
        assert_eq!(
            plain_nbt.get("CollisionRule").and_then(|t| t.as_str()),
            Some("never")
        );
        assert_eq!(Team::from_nbt(&plain_nbt).unwrap(), plain);
    }

    #[test]
    fn collision_rule_allows_push_quatre_regles() {
        let team = |name: &str, rule: CollisionRule| Team {
            name: name.to_string(),
            display_name: name.to_string(),
            collision_rule: rule,
            ..Default::default()
        };
        let always = team("a", CollisionRule::Always);
        let never = team("n", CollisionRule::Never);
        let own = team("o", CollisionRule::PushOwnTeam);
        let other = team("x", CollisionRule::PushOtherTeams);
        // Même nom d'équipe = alliés (`isAlliedTo`), même si le display diffère.
        let allied_own = Team {
            display_name: "O2".to_string(),
            ..own.clone()
        };
        let allied_other = Team {
            display_name: "X2".to_string(),
            ..other.clone()
        };

        // Sans équipe / défaut : toujours poussable.
        assert!(collision_rule_allows_push(None, None));
        assert!(collision_rule_allows_push(Some(&always), None));
        assert!(collision_rule_allows_push(None, Some(&always)));
        // NEVER d'un des deux camps : jamais poussable.
        assert!(!collision_rule_allows_push(Some(&never), None));
        assert!(!collision_rule_allows_push(None, Some(&never)));
        assert!(!collision_rule_allows_push(Some(&never), Some(&always)));
        assert!(!collision_rule_allows_push(Some(&always), Some(&never)));

        // Alliés (même équipe) vs non alliés.
        assert!(always.is_allied_to(Some(&always)));
        assert!(own.is_allied_to(Some(&allied_own)));
        assert!(!always.is_allied_to(Some(&own)));

        // PUSH_OWN_TEAM : refuse les alliés, autorise les autres équipes.
        assert!(!collision_rule_allows_push(Some(&own), Some(&allied_own)));
        assert!(!collision_rule_allows_push(Some(&allied_own), Some(&own)));
        assert!(collision_rule_allows_push(Some(&own), Some(&always)));
        assert!(collision_rule_allows_push(Some(&always), Some(&own)));
        assert!(collision_rule_allows_push(Some(&own), None));

        // PUSH_OTHER_TEAMS : autorise les alliés, refuse les autres équipes.
        assert!(collision_rule_allows_push(Some(&other), Some(&allied_other)));
        assert!(collision_rule_allows_push(Some(&allied_other), Some(&other)));
        assert!(!collision_rule_allows_push(Some(&other), Some(&always)));
        assert!(!collision_rule_allows_push(Some(&always), Some(&other)));
        assert!(!collision_rule_allows_push(Some(&other), None));
        assert!(!collision_rule_allows_push(None, Some(&other)));

        // PUSH_OWN_TEAM + PUSH_OTHER_TEAMS : non alliés → refusé par
        // PUSH_OTHER_TEAMS ; alliés → refusé par PUSH_OWN_TEAM.
        assert!(!collision_rule_allows_push(Some(&own), Some(&other)));
        assert!(!collision_rule_allows_push(Some(&other), Some(&own)));
        let own_other = Team {
            collision_rule: CollisionRule::PushOtherTeams,
            ..own.clone()
        };
        assert!(!collision_rule_allows_push(Some(&own), Some(&own_other)));
    }

    #[test]
    fn scores_tries_decroissants_puis_nom() {
        let mut board = Scoreboard::new();
        board.add_objective("points", ScoreboardCriterion::Dummy, "Points");
        board.set_score("points", "b", 10);
        board.set_score("points", "a", 10);
        board.set_score("points", "c", 30);
        let sorted = board.objective("points").unwrap().sorted_scores();
        assert_eq!(
            sorted,
            vec![
                ("c".to_string(), 30),
                ("a".to_string(), 10),
                ("b".to_string(), 10)
            ]
        );
    }
}
