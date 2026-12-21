// world/scoreboard.rs - Système de scoreboard Vanilla
//
// Gère les objectifs, les scores des joueurs et entités, et l'affichage
// (list, sidebar, below_name). Les commandes `/scoreboard` remplissent ce
// registre (voir `command::commands`) ; l'affichage à l'écran reste à câbler.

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

#[derive(Debug, Clone, Default)]
pub struct Team {
    pub name: String,
    pub display_name: String,
    pub prefix: String,
    pub suffix: String,
    pub color: String,
    pub members: Vec<String>,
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
