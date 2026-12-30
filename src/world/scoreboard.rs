// world/scoreboard.rs - Système de scoreboard Vanilla
//
// Gère les objectifs, les scores des joueurs et entités, et l'affichage
// (list, sidebar, below_name). Les commandes `/scoreboard` et `/team`
// remplissent ce registre (voir `command::commands`) ; l'affichage à l'écran
// reste à câbler.
//
// Équipes : `Team` porte tous les champs de `PlayerTeam` 1.20.1 :
//   - `friendly_fire` (`allowFriendlyFire`, défaut Vanilla `true` —
//     `PlayerTeam.java:24`) ;
//   - `see_friendly_invisibles` (défaut `true`) ;
//   - `nametag_visibility` / `death_message_visibility` (`Team.Visibility` :
//     `always`, `never`, `hideForOtherTeams`, `hideForOwnTeam`, défaut
//     `always`) ;
//   - `color` (`ChatFormatting.getName`, vide = `RESET`), `collision_rule`
//     (`Team.CollisionRule`), préfixe/suffixe/membres.
// Verrou `trigger` : `ScoreboardObjective.locked` reproduit `Score.locked`
// (tout nouveau score est verrouillé ; `/scoreboard players enable` le libère
// sur un objectif `trigger`, `/trigger` le consomme puis le re-verrouille).
// Sérialisés en NBT `ScoreboardSaveData` (`AllowFriendlyFire`,
// `SeeFriendlyInvisibles`, `NameTagVisibility`, `DeathMessageVisibility`,
// `TeamColor`, `CollisionRule`…) et en JSON rétrocompatible (champs absents =
// défauts Vanilla). Les règles de jeu sont portées par
// [`collision_rule_allows_push`], [`team_can_harm`], [`is_invisible_to`],
// [`name_tag_visible`] et [`death_message_visible`].

use std::collections::{BTreeMap, HashMap, HashSet};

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
    /// `Score.locked` (1.20.1 : `true` à la création d'un `Score`, libéré par
    /// `/scoreboard players enable` puis re-verrouillé par `/trigger`).
    /// Seuls les objectifs `trigger` utilisent cet état.
    pub locked: HashSet<String>,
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

/// `Team.Visibility` (1.20.1) : visibilité des nametags et des messages de mort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    /// `ALWAYS("always", 0)` — défaut.
    #[default]
    Always,
    Never,
    HideForOtherTeams,
    HideForOwnTeam,
}

impl Visibility {
    /// Tous les noms Vanilla (`Team.Visibility.getAllNames` / littéraux de
    /// `/team modify … nametagVisibility|deathMessageVisibility`).
    pub const NAMES: [&'static str; 4] = [
        "never",
        "hideForOtherTeams",
        "hideForOwnTeam",
        "always",
    ];

    /// `Team.Visibility.byName` (noms camelCase Vanilla).
    pub fn by_name(name: &str) -> Option<Self> {
        match name {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "hideForOtherTeams" => Some(Self::HideForOtherTeams),
            "hideForOwnTeam" => Some(Self::HideForOwnTeam),
            _ => None,
        }
    }

    /// Nom Vanilla (`Team.Visibility.name`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Never => "never",
            Self::HideForOtherTeams => "hideForOtherTeams",
            Self::HideForOwnTeam => "hideForOwnTeam",
        }
    }

    /// `Team.Visibility.id` (`0..=3`).
    pub fn id(self) -> u8 {
        match self {
            Self::Always => 0,
            Self::Never => 1,
            Self::HideForOtherTeams => 2,
            Self::HideForOwnTeam => 3,
        }
    }

    /// Clé de traduction du nom affiché (`team.visibility.<name>`).
    pub fn translation_key(self) -> String {
        format!("team.visibility.{}", self.name())
    }

    /// Nom affiché traduit (`Visibility.getDisplayName`), repli anglais.
    pub fn display_name(self) -> String {
        let key = self.translation_key();
        let translated = crate::minecraft_data::lang(&key);
        if !translated.is_empty() {
            return translated.to_string();
        }
        match self {
            Self::Always => "Always",
            Self::Never => "Never",
            Self::HideForOtherTeams => "Hide for other teams",
            Self::HideForOwnTeam => "Hide for own team",
        }
        .to_string()
    }
}

/// Noms des 16 couleurs `ChatFormatting` (`ColorArgument.color`).
pub const COLOR_NAMES: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];

/// `ChatFormatting.getByName` + filtre `ColorArgument.parse` : normalise
/// comme `cleanName` (minuscules, lettres ASCII seules), accepte les 16
/// couleurs et `reset` (comme `ChatFormatting.RESET.isFormat() == false`),
/// refuse les formats (`bold`, `italic`…). Retourne le nom canonique.
pub fn chat_color_by_name(name: &str) -> Option<&'static str> {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean == "reset" {
        return Some("reset");
    }
    COLOR_NAMES
        .iter()
        .copied()
        .find(|color| color.replace('_', "") == clean)
}

/// Vrai si la chaîne de couleur d'équipe représente `ChatFormatting.RESET`
/// (chaîne vide ou `"reset"`, valeur par défaut de `PlayerTeam.color`).
pub fn is_reset_color(color: &str) -> bool {
    color.is_empty() || color == "reset"
}

/// Couleur d'équipe (`ChatFormatting`) → RGB normalisé 0..1 pour
/// `Entity.getTeamColor()` (`16777215` blanc quand l'équipe est absente ou
/// `RESET`, comme Vanilla).
pub fn team_color_rgb(color: &str) -> [f32; 3] {
    if is_reset_color(color) {
        return [1.0, 1.0, 1.0];
    }
    crate::command::components::NAMED_COLORS
        .iter()
        .find(|(name, _, _)| *name == color)
        .map(|(_, _, rgb)| [rgb[0], rgb[1], rgb[2]])
        .unwrap_or([1.0, 1.0, 1.0])
}

#[derive(Debug, Clone, PartialEq)]
pub struct Team {
    pub name: String,
    pub display_name: String,
    pub prefix: String,
    pub suffix: String,
    /// `ChatFormatting.getName` de la couleur d'équipe (`""` = `RESET`).
    pub color: String,
    pub members: Vec<String>,
    /// `PlayerTeam.collisionRule` (`getCollisionRule`, défaut `ALWAYS`).
    pub collision_rule: CollisionRule,
    /// `PlayerTeam.allowFriendlyFire` (`AllowFriendlyFire`, défaut Vanilla
    /// `true` : `PlayerTeam.java:24`).
    pub friendly_fire: bool,
    /// `PlayerTeam.seeFriendlyInvisibles` (`SeeFriendlyInvisibles`, défaut
    /// `true`).
    pub see_friendly_invisibles: bool,
    /// `PlayerTeam.nameTagVisibility` (`NameTagVisibility`, défaut `ALWAYS`).
    pub nametag_visibility: Visibility,
    /// `PlayerTeam.deathMessageVisibility` (`DeathMessageVisibility`, défaut
    /// `ALWAYS`).
    pub death_message_visibility: Visibility,
}

impl Default for Team {
    fn default() -> Self {
        Self {
            name: String::new(),
            display_name: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            color: String::new(),
            members: Vec::new(),
            collision_rule: CollisionRule::Always,
            friendly_fire: true,
            see_friendly_invisibles: true,
            nametag_visibility: Visibility::Always,
            death_message_visibility: Visibility::Always,
        }
    }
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

    /// `Team.isAllowFriendlyFire` (`PlayerTeam.allowFriendlyFire`).
    pub fn allows_friendly_fire(&self) -> bool {
        self.friendly_fire
    }

    /// `Team.canSeeFriendlyInvisibles`.
    pub fn can_see_friendly_invisibles(&self) -> bool {
        self.see_friendly_invisibles
    }

    /// `PlayerTeam.getFormattedName` en texte brut : préfixe + nom + suffixe.
    pub fn formatted_member_name(&self, name: &str) -> String {
        format!("{}{}{}", self.prefix, name, self.suffix)
    }

    /// `ScoreboardSaveData.saveTeams` : `Name`, `DisplayName` (composant JSON),
    /// `TeamColor` (si coloré), `AllowFriendlyFire`, `SeeFriendlyInvisibles`,
    /// `MemberNamePrefix`/`MemberNameSuffix`, `NameTagVisibility`,
    /// `DeathMessageVisibility`, `CollisionRule` (nom Vanilla) et `Players`
    /// (liste de chaînes).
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
        if !is_reset_color(&self.color) {
            tag.set("TeamColor", Tag::String(self.color.clone()));
        }
        tag.set(
            "AllowFriendlyFire",
            Tag::Byte(i8::from(self.friendly_fire)),
        );
        tag.set(
            "SeeFriendlyInvisibles",
            Tag::Byte(i8::from(self.see_friendly_invisibles)),
        );
        tag.set(
            "MemberNamePrefix",
            Tag::String(crate::minecraft_data::component_json_text(&self.prefix)),
        );
        tag.set(
            "MemberNameSuffix",
            Tag::String(crate::minecraft_data::component_json_text(&self.suffix)),
        );
        tag.set(
            "NameTagVisibility",
            Tag::String(self.nametag_visibility.name().to_string()),
        );
        tag.set(
            "DeathMessageVisibility",
            Tag::String(self.death_message_visibility.name().to_string()),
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
    /// les champs booléens/visibilité absents retombent sur les défauts du
    /// constructeur `PlayerTeam` (`AllowFriendlyFire`/`SeeFriendlyInvisibles`
    /// = `true`, visibilités = `ALWAYS`), comme `loadTeams` qui ne rappelle
    /// les setters que si la clé existe ; `CollisionRule` inconnu ou absent
    /// retombe sur `ALWAYS` (`CollisionRule.byName == null`).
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
        // NBT booléen = Byte(0/1) (`CompoundTag.getBoolean`).
        let bool_field = |key: &str| {
            field(key).and_then(|tag| match tag {
                Tag::Byte(v) => Some(*v != 0),
                _ => None,
            })
        };
        let defaults = Team::default();
        let friendly_fire = bool_field("AllowFriendlyFire").unwrap_or(defaults.friendly_fire);
        let see_friendly_invisibles =
            bool_field("SeeFriendlyInvisibles").unwrap_or(defaults.see_friendly_invisibles);
        let nametag_visibility = field("NameTagVisibility")
            .and_then(Tag::as_str)
            .and_then(Visibility::by_name)
            .unwrap_or(defaults.nametag_visibility);
        let death_message_visibility = field("DeathMessageVisibility")
            .and_then(Tag::as_str)
            .and_then(Visibility::by_name)
            .unwrap_or(defaults.death_message_visibility);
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
            friendly_fire,
            see_friendly_invisibles,
            nametag_visibility,
            death_message_visibility,
        })
    }

    /// Forme JSON (sérialisation native des équipes) : mêmes champs que le
    /// NBT, `collision_rule` et les visibilités sous leur nom Vanilla.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "display_name": self.display_name,
            "prefix": self.prefix,
            "suffix": self.suffix,
            "color": self.color,
            "collision_rule": self.collision_rule.name(),
            "friendly_fire": self.friendly_fire,
            "see_friendly_invisibles": self.see_friendly_invisibles,
            "nametag_visibility": self.nametag_visibility.name(),
            "death_message_visibility": self.death_message_visibility.name(),
            "members": self.members,
        })
    }

    /// Relit la forme JSON de [`Team::to_json`] (tolérante : champs absents
    /// aux valeurs par défaut Vanilla, `name` requis ; accepte aussi les clés
    /// camelCase Java pour les nouveaux champs).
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
        let defaults = Team::default();
        let bool_key = |keys: &[&str], default: bool| {
            keys.iter()
                .find_map(|key| obj.get(*key).and_then(serde_json::Value::as_bool))
                .unwrap_or(default)
        };
        let friendly_fire = bool_key(
            &["friendly_fire", "friendlyFire", "allow_friendly_fire", "AllowFriendlyFire"],
            defaults.friendly_fire,
        );
        let see_friendly_invisibles = bool_key(
            &[
                "see_friendly_invisibles",
                "seeFriendlyInvisibles",
                "SeeFriendlyInvisibles",
            ],
            defaults.see_friendly_invisibles,
        );
        let visibility_key = |keys: &[&str], default: Visibility| {
            keys.iter()
                .find_map(|key| obj.get(*key).and_then(serde_json::Value::as_str))
                .and_then(Visibility::by_name)
                .unwrap_or(default)
        };
        let nametag_visibility = visibility_key(
            &[
                "nametag_visibility",
                "name_tag_visibility",
                "nameTagVisibility",
                "NameTagVisibility",
            ],
            defaults.nametag_visibility,
        );
        let death_message_visibility = visibility_key(
            &[
                "death_message_visibility",
                "deathMessageVisibility",
                "DeathMessageVisibility",
            ],
            defaults.death_message_visibility,
        );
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
            friendly_fire,
            see_friendly_invisibles,
            nametag_visibility,
            death_message_visibility,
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

/// `Player.canHarmPlayer(Player)` (1.20.1) : vrai si l'attaquant n'a pas
/// d'équipe, si les deux équipes ne sont pas alliées, ou si l'équipe de
/// l'attaquant autorise le friendly fire (`allowFriendlyFire`). Comme en Java,
/// seule l'équipe de l'attaquant est consultée.
pub fn team_can_harm(attacker_team: Option<&Team>, target_team: Option<&Team>) -> bool {
    let Some(team) = attacker_team else {
        return true;
    };
    if !team.is_allied_to(target_team) {
        return true;
    }
    team.allows_friendly_fire()
}

/// `Entity.isInvisibleTo(Player)` : une entité invisible n'est vue que si le
/// spectateur partage la même équipe et que celle-ci a
/// `seeFriendlyInvisibles` (`canSeeFriendlyInvisibles`) actif. Le spectateur
/// spectateur de jeu (`isSpectator`) est traité par l'appelant.
pub fn is_invisible_to(
    entity_team: Option<&Team>,
    viewer_team: Option<&Team>,
    invisible: bool,
) -> bool {
    if !invisible {
        return false;
    }
    match (entity_team, viewer_team) {
        (Some(team), Some(viewer)) => {
            !(team.is_allied_to(Some(viewer)) && team.can_see_friendly_invisibles())
        }
        _ => true,
    }
}

/// `LivingEntityRenderer.shouldShowName` (partie équipes, 1.20.1) :
///  - `ALWAYS` → visible ;
///  - `NEVER` → caché ;
///  - `HIDE_FOR_OTHER_TEAMS` → visible pour la même équipe (ou si le
///    spectateur n'a pas d'équipe : `team1 == null ? flag : …`) ;
///  - `HIDE_FOR_OWN_TEAM` → visible pour les autres équipes seulement.
///
/// `visible` = `!entity.isInvisibleTo(localPlayer)`.
pub fn name_tag_visible(
    team: Option<&Team>,
    viewer_team: Option<&Team>,
    visible: bool,
) -> bool {
    let Some(team) = team else {
        return visible;
    };
    match team.nametag_visibility {
        Visibility::Always => visible,
        Visibility::Never => false,
        Visibility::HideForOtherTeams => match viewer_team {
            None => visible,
            Some(viewer) => {
                team.is_allied_to(Some(viewer))
                    && (team.can_see_friendly_invisibles() || visible)
            }
        },
        Visibility::HideForOwnTeam => match viewer_team {
            None => visible,
            Some(viewer) => !team.is_allied_to(Some(viewer)) && visible,
        },
    }
}

/// `ServerPlayer.die` / `PlayerList.broadcastSystemToTeam|AllExceptTeam` :
/// visibilité du message de mort d'un joueur de `team` pour un destinataire
/// de `viewer_team` :
///  - `NEVER` → personne ;
///  - `HIDE_FOR_OTHER_TEAMS` → membres de la même équipe uniquement
///    (`broadcastSystemToTeam`) ;
///  - `HIDE_FOR_OWN_TEAM` → tout le monde sauf la même équipe
///    (`broadcastSystemToAllExceptTeam`) ;
///  - `ALWAYS` (ou pas d'équipe) → tout le monde.
pub fn death_message_visible(team: Option<&Team>, viewer_team: Option<&Team>) -> bool {
    let Some(team) = team else {
        return true;
    };
    let allied = viewer_team.is_some_and(|viewer| team.is_allied_to(Some(viewer)));
    match team.death_message_visibility {
        Visibility::Always => true,
        Visibility::Never => false,
        Visibility::HideForOtherTeams => allied,
        Visibility::HideForOwnTeam => !allied,
    }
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
                locked: HashSet::new(),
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

    /// Fixe un score. Faux si l'objectif n'existe pas. Un score nouvellement
    /// créé est verrouillé (`new Score(...)` : `locked = true`).
    pub fn set_score(&mut self, objective: &str, entity: &str, score: i32) -> bool {
        match self.objectives.get_mut(objective) {
            Some(obj) => {
                let existed = obj.scores.contains_key(entity);
                obj.scores.insert(entity.to_string(), score);
                if !existed {
                    obj.locked.insert(entity.to_string());
                }
                true
            }
            None => false,
        }
    }

    /// Ajoute `delta` au score (créé à 0 s'il manque). `None` sans objectif.
    pub fn add_score(&mut self, objective: &str, entity: &str, delta: i32) -> Option<i32> {
        let obj = self.objectives.get_mut(objective)?;
        let existed = obj.scores.contains_key(entity);
        let score = obj.scores.entry(entity.to_string()).or_insert(0);
        *score = score.saturating_add(delta);
        if !existed {
            obj.locked.insert(entity.to_string());
        }
        Some(*score)
    }

    /// Retire `delta` au score (plancher Vanilla à … pas de plancher, `-i32::MAX`
    /// reste borné par `saturating_sub`). `None` sans objectif.
    pub fn remove_score(&mut self, objective: &str, entity: &str, delta: i32) -> Option<i32> {
        let obj = self.objectives.get_mut(objective)?;
        let existed = obj.scores.contains_key(entity);
        let score = obj.scores.entry(entity.to_string()).or_insert(0);
        *score = score.saturating_sub(delta);
        if !existed {
            obj.locked.insert(entity.to_string());
        }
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
            .map(|obj| {
                obj.locked.remove(entity);
                obj.scores.remove(entity).is_some()
            })
            .unwrap_or(false)
    }

    /// Retire toutes les lignes d'une entité (`players reset <target>`).
    pub fn reset_entity(&mut self, entity: &str) -> usize {
        let mut removed = 0;
        for obj in self.objectives.values_mut() {
            obj.locked.remove(entity);
            if obj.scores.remove(entity).is_some() {
                removed += 1;
            }
        }
        removed
    }

    /// `/scoreboard players enable` sur un objectif `trigger` : crée le score
    /// à 0 s'il manque et retire le verrou. Renvoie `false` si l'objectif
    /// n'existe pas, n'est pas `trigger`, ou si le score est déjà déverrouillé.
    pub fn enable_trigger(&mut self, objective: &str, entity: &str) -> Option<bool> {
        let obj = self.objectives.get_mut(objective)?;
        if !matches!(obj.criterion, ScoreboardCriterion::Trigger) {
            return Some(false);
        }
        let already_enabled =
            obj.scores.contains_key(entity) && !obj.locked.contains(entity);
        if already_enabled {
            return Some(false);
        }
        obj.scores.entry(entity.to_string()).or_insert(0);
        obj.locked.remove(entity);
        Some(true)
    }

    /// Un score existe-t-il et est-il verrouillé (`Score.isLocked`) ?
    pub fn score_locked(&self, objective: &str, entity: &str) -> Option<bool> {
        let obj = self.objectives.get(objective)?;
        if !obj.scores.contains_key(entity) {
            return None;
        }
        Some(obj.locked.contains(entity))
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

    /// `Player.canHarmPlayer` sur des noms scoreboard : `target` peut être
    /// absent du scoreboard (`None`/inconnu = pas d'équipe → frappable).
    pub fn member_can_harm(&self, attacker: &str, target: Option<&str>) -> bool {
        let attacker_team = self.player_team(attacker);
        let target_team = target.and_then(|name| self.player_team(name));
        team_can_harm(attacker_team, target_team)
    }

    /// Variante avec deux noms (l'inconnu n'appartient à aucune équipe).
    pub fn members_can_harm(&self, attacker: &str, target: &str) -> bool {
        self.member_can_harm(attacker, Some(target))
    }

    /// `Entity.isInvisibleTo(Player)` pour l'entité `entity` vue par
    /// `viewer` (nom scoreboard de chacun).
    pub fn is_invisible_to(&self, entity: &str, viewer: &str, invisible: bool) -> bool {
        is_invisible_to(
            self.player_team(entity),
            self.player_team(viewer),
            invisible,
        )
    }

    /// Vrai si `viewer` voit l'entité `entity` (visible, ou invisible mais
    /// alliée avec `seeFriendlyInvisibles`).
    pub fn entity_visible_to(&self, entity: &str, viewer: &str, invisible: bool) -> bool {
        !self.is_invisible_to(entity, viewer, invisible)
    }

    /// `LivingEntityRenderer.shouldShowName` pour l'entité `entity` vue par
    /// `viewer` (`visible` = `entity_visible_to`).
    pub fn name_tag_visible_to(&self, entity: &str, viewer: &str, visible: bool) -> bool {
        name_tag_visible(
            self.player_team(entity),
            self.player_team(viewer),
            visible,
        )
    }

    /// `ServerPlayer.die` : le message de mort de `dead` est-il visible pour
    /// `viewer` ?
    pub fn death_message_visible_to(&self, dead: &str, viewer: &str) -> bool {
        death_message_visible(self.player_team(dead), self.player_team(viewer))
    }

    /// Incrémente le score de `holder` dans tous les objectifs satisfaisant
    /// `matches` (`Scoreboard.forAllObjectives(..., Score::increment)`).
    /// Retourne le nombre d'objectifs mis à jour.
    fn increment_matching(
        &mut self,
        matches: impl Fn(&ScoreboardCriterion) -> bool,
        holder: &str,
    ) -> usize {
        let mut updated = 0usize;
        for objective in self.objectives.values_mut() {
            if !matches(&objective.criterion) {
                continue;
            }
            let score = objective.scores.entry(holder.to_string()).or_insert(0);
            *score = score.saturating_add(1);
            updated += 1;
        }
        updated
    }

    /// Affecte `value` au score de `holder` dans tous les objectifs du critère
    /// exact (`ServerPlayer.updateScoreForCriteria` → `Score::setScore`).
    /// Retourne le nombre d'objectifs mis à jour.
    pub fn set_criteria_value(
        &mut self,
        criterion: &ScoreboardCriterion,
        holder: &str,
        value: i32,
    ) -> usize {
        let mut updated = 0usize;
        for objective in self.objectives.values_mut() {
            if &objective.criterion == criterion {
                objective.scores.insert(holder.to_string(), value);
                updated += 1;
            }
        }
        updated
    }

    /// `ServerPlayer.die` : `forAllObjectives(ObjectiveCriteria.DEATH_COUNT,
    /// scoreboardName, Score::increment)`. Retourne le nombre d'objectifs
    /// `deathCount` incrémentés.
    pub fn on_player_death(&mut self, holder: &str) -> usize {
        self.increment_matching(
            |criterion| matches!(criterion, ScoreboardCriterion::DeathCount),
            holder,
        )
    }

    /// `ServerPlayer.awardKillScore` + `handleTeamKill` : incrémente
    /// `totalKillCount` pour le tueur, `playerKillCount` si la victime est un
    /// joueur, `teamkill.<couleur>` du tueur (couleur de l'équipe de la
    /// victime) et `killedByTeam.<couleur>` de la victime (couleur de
    /// l'équipe du tueur). Les équipes `RESET` (sans couleur) n'incrémentent
    /// aucun objectif d'équipe, comme `PlayerTeam.getColor().getId() == -1`.
    pub fn on_kill(&mut self, killer: &str, victim: &str, victim_is_player: bool) -> usize {
        let team_color = |board: &Scoreboard, member: &str| -> Option<String> {
            board
                .player_team(member)
                .map(|team| team.color.as_str())
                .filter(|color| !is_reset_color(color))
                .and_then(chat_color_by_name)
                .map(str::to_string)
        };
        let victim_color = team_color(self, victim);
        let killer_color = team_color(self, killer);
        let mut updated = 0usize;
        updated += self.increment_matching(
            |criterion| matches!(criterion, ScoreboardCriterion::TotalKillCount),
            killer,
        );
        if victim_is_player {
            updated += self.increment_matching(
                |criterion| matches!(criterion, ScoreboardCriterion::PlayerKillCount),
                killer,
            );
        }
        if let Some(color) = victim_color {
            updated += self.increment_matching(
                |criterion| matches!(criterion, ScoreboardCriterion::TeamKill(c) if *c == color),
                killer,
            );
        }
        if let Some(color) = killer_color {
            updated += self.increment_matching(
                |criterion| matches!(criterion, ScoreboardCriterion::KilledByTeam(c) if *c == color),
                victim,
            );
        }
        updated
    }
}

/// Valeurs du joueur local lues par `ServerPlayer.doTick` pour les objectifs
/// en lecture seule (`ObjectiveCriteria.HEALTH/FOOD/AIR/ARMOR/EXPERIENCE/LEVEL`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerCriteriaValues {
    /// `getHealth() + getAbsorptionAmount()`.
    pub health_absorption: f32,
    /// `FoodData.getFoodLevel()`.
    pub food: i32,
    /// `Entity.getAirSupply()`.
    pub air: i32,
    /// `Player.getArmorValue()`.
    pub armor: i32,
    /// `Player.totalExperience`.
    pub xp: i32,
    /// `Player.experienceLevel`.
    pub level: i32,
}

/// Suivi des `lastRecorded*` de `ServerPlayer.doTick` : dès qu'une valeur
/// change, tous les objectifs du critère correspondant reçoivent la nouvelle
/// valeur (`Mth.ceil` pour la santé et les flottants). Les champs sont
/// initialisés au premier tick (sentinelles Vanilla `MIN_VALUE`), puis les
/// critères ne sont réécrits que sur changement, comme Java.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScoreboardCriteriaTracker {
    initialized: bool,
    health_absorption: f32,
    food: i32,
    air: i32,
    armor: i32,
    xp: i32,
    level: i32,
}

impl ScoreboardCriteriaTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Réinitialise le suivi (nouveau monde ou réapparition : nouveau
    /// `ServerPlayer` avec sentinelles).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Met à jour les objectifs en lecture seule du tableau de bord depuis les
    /// valeurs courantes du joueur. Retourne le nombre de critères modifiés
    /// (0 si rien n'a changé).
    pub fn update(
        &mut self,
        board: &mut Scoreboard,
        holder: &str,
        values: &PlayerCriteriaValues,
    ) -> usize {
        let mut changed = 0usize;
        if !self.initialized || self.health_absorption != values.health_absorption {
            self.health_absorption = values.health_absorption;
            board.set_criteria_value(
                &ScoreboardCriterion::Health,
                holder,
                values.health_absorption.ceil() as i32,
            );
            changed += 1;
        }
        if !self.initialized || self.food != values.food {
            self.food = values.food;
            board.set_criteria_value(&ScoreboardCriterion::Food, holder, values.food);
            changed += 1;
        }
        if !self.initialized || self.air != values.air {
            self.air = values.air;
            board.set_criteria_value(&ScoreboardCriterion::Air, holder, values.air);
            changed += 1;
        }
        if !self.initialized || self.armor != values.armor {
            self.armor = values.armor;
            board.set_criteria_value(&ScoreboardCriterion::Armor, holder, values.armor);
            changed += 1;
        }
        if !self.initialized || self.xp != values.xp {
            self.xp = values.xp;
            board.set_criteria_value(&ScoreboardCriterion::Xp, holder, values.xp);
            changed += 1;
        }
        if !self.initialized || self.level != values.level {
            self.level = values.level;
            board.set_criteria_value(&ScoreboardCriterion::Level, holder, values.level);
            changed += 1;
        }
        self.initialized = true;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_anvil::nbt::Tag;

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
            friendly_fire: false,
            see_friendly_invisibles: false,
            nametag_visibility: Visibility::HideForOtherTeams,
            death_message_visibility: Visibility::HideForOwnTeam,
        };
        let nbt = team.to_nbt();
        // Clés Java `ScoreboardSaveData.saveTeams`.
        assert_eq!(
            nbt.get("CollisionRule").and_then(|t| t.as_str()),
            Some("pushOwnTeam")
        );
        assert_eq!(nbt.get("TeamColor").and_then(|t| t.as_str()), Some("blue"));
        assert_eq!(
            nbt.get("AllowFriendlyFire").and_then(Tag::as_i8),
            Some(0)
        );
        assert_eq!(
            nbt.get("SeeFriendlyInvisibles").and_then(Tag::as_i8),
            Some(0)
        );
        assert_eq!(
            nbt.get("NameTagVisibility").and_then(Tag::as_str),
            Some("hideForOtherTeams")
        );
        assert_eq!(
            nbt.get("DeathMessageVisibility").and_then(Tag::as_str),
            Some("hideForOwnTeam")
        );
        let back = Team::from_nbt(&nbt).expect("équipe relue");
        assert_eq!(back, team);
        // JSON aller-retour.
        let json = team.to_json();
        assert_eq!(json["collision_rule"], "pushOwnTeam");
        assert_eq!(json["friendly_fire"], false);
        assert_eq!(json["see_friendly_invisibles"], false);
        assert_eq!(json["nametag_visibility"], "hideForOtherTeams");
        assert_eq!(json["death_message_visibility"], "hideForOwnTeam");
        assert_eq!(Team::from_json(&json), Some(team));

        // `CollisionRule` inconnu/absent → défaut `ALWAYS` (byName == null).
        // Booléens/visibilités absents → défauts du constructeur `PlayerTeam`
        // (`true`, `true`, `ALWAYS`, `ALWAYS`).
        let unknown = mc_anvil::nbt::Tag::Compound(vec![
            (
                "Name".to_string(),
                mc_anvil::nbt::Tag::String("t".to_string()),
            ),
            (
                "CollisionRule".to_string(),
                mc_anvil::nbt::Tag::String("bogus".to_string()),
            ),
            (
                "NameTagVisibility".to_string(),
                mc_anvil::nbt::Tag::String("bogus".to_string()),
            ),
        ]);
        let unknown_team = Team::from_nbt(&unknown).unwrap();
        assert_eq!(unknown_team.collision_rule, CollisionRule::Always);
        assert!(unknown_team.friendly_fire);
        assert!(unknown_team.see_friendly_invisibles);
        assert_eq!(unknown_team.nametag_visibility, Visibility::Always);
        assert_eq!(unknown_team.death_message_visibility, Visibility::Always);

        // JSON hérité (avant la vague « équipes ») : champs absents → défauts
        // Vanilla, pas d'échec de lecture.
        let legacy = serde_json::json!({
            "name": "old",
            "display_name": "Old",
            "prefix": "",
            "suffix": "",
            "color": "",
            "collision_rule": "always",
            "members": ["Player"],
        });
        let legacy_team = Team::from_json(&legacy).expect("JSON rétrocompatible");
        assert_eq!(legacy_team, Team {
            name: "old".to_string(),
            display_name: "Old".to_string(),
            members: vec!["Player".to_string()],
            ..Default::default()
        });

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
            plain_nbt.get("CollisionRule").and_then(Tag::as_str),
            Some("never")
        );
        assert_eq!(Team::from_nbt(&plain_nbt).unwrap(), plain);
        // Les booléens sont toujours écrits, même aux valeurs par défaut.
        assert_eq!(plain_nbt.get("AllowFriendlyFire").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            plain_nbt.get("SeeFriendlyInvisibles").and_then(Tag::as_i8),
            Some(1)
        );
    }

    #[test]
    fn visibility_parsing_ids_et_noms() {
        for (name, vis, id) in [
            ("always", Visibility::Always, 0),
            ("never", Visibility::Never, 1),
            ("hideForOtherTeams", Visibility::HideForOtherTeams, 2),
            ("hideForOwnTeam", Visibility::HideForOwnTeam, 3),
        ] {
            assert_eq!(Visibility::by_name(name), Some(vis));
            assert_eq!(vis.name(), name);
            assert_eq!(vis.id(), id);
            assert_eq!(vis.translation_key(), format!("team.visibility.{name}"));
            assert!(!vis.display_name().is_empty());
        }
        assert_eq!(Visibility::by_name("ALWAYS"), None);
        assert_eq!(Visibility::by_name(""), None);
        assert_eq!(Visibility::default(), Visibility::Always);
        assert_eq!(Visibility::NAMES, [
            "never",
            "hideForOtherTeams",
            "hideForOwnTeam",
            "always"
        ]);
    }

    #[test]
    fn couleurs_chatformatting() {
        for name in COLOR_NAMES {
            assert_eq!(chat_color_by_name(name), Some(name));
        }
        // `ChatFormatting.cleanName` : casse et séparateurs ignorés.
        assert_eq!(chat_color_by_name("DARK_BLUE"), Some("dark_blue"));
        assert_eq!(chat_color_by_name("darkblue"), Some("dark_blue"));
        assert_eq!(chat_color_by_name("dark-blue"), Some("dark_blue"));
        assert_eq!(chat_color_by_name("reset"), Some("reset"));
        // Formats refusés par `ColorArgument` (`isFormat`), couleurs inconnues.
        assert_eq!(chat_color_by_name("bold"), None);
        assert_eq!(chat_color_by_name("italic"), None);
        assert_eq!(chat_color_by_name("mauve"), None);
        assert_eq!(chat_color_by_name(""), None);
        assert!(is_reset_color(""));
        assert!(is_reset_color("reset"));
        assert!(!is_reset_color("red"));
    }

    #[test]
    fn friendly_fire_et_invisibilite_alliee() {
        let mut board = Scoreboard::new();
        board.add_team(Team {
            name: "bleu".to_string(),
            display_name: "Bleu".to_string(),
            members: vec!["Alice".to_string(), "Bob".to_string()],
            friendly_fire: false,
            see_friendly_invisibles: true,
            ..Default::default()
        });
        board.add_team(Team {
            name: "rouge".to_string(),
            display_name: "Rouge".to_string(),
            members: vec!["Carol".to_string()],
            ..Default::default()
        });

        // `Player.canHarmPlayer` : même équipe → suit `allowFriendlyFire`.
        assert!(!board.members_can_harm("Alice", "Bob"));
        // Une autre équipe ou un joueur sans équipe reste frappable.
        assert!(board.members_can_harm("Alice", "Carol"));
        assert!(board.members_can_harm("Alice", "inconnu"));
        // Sans équipe : toujours frappable.
        assert!(board.members_can_harm("inconnu", "Alice"));
        assert!(board.members_can_harm("inconnu", "inconnu"));
        // Seule l'équipe de l'attaquant est consultée (comme Java).
        assert!(board.members_can_harm("Carol", "Alice"));
        // Friendly fire activé : les alliés peuvent se frapper.
        board.team_mut("bleu").unwrap().friendly_fire = true;
        assert!(board.members_can_harm("Alice", "Bob"));
        // Cible inconnue/absente (`None`) : frappable.
        assert!(board.member_can_harm("Alice", None));

        // Invisibilité : un allié voit l'invisible si `seeFriendlyInvisibles`.
        board.team_mut("bleu").unwrap().see_friendly_invisibles = true;
        assert!(!board.is_invisible_to("Alice", "Bob", true));
        assert!(board.entity_visible_to("Alice", "Bob", true));
        // Une autre équipe ou un joueur sans équipe ne le voit pas.
        assert!(board.is_invisible_to("Alice", "Carol", true));
        assert!(board.is_invisible_to("Alice", "inconnu", true));
        // Joueur non invisible : toujours visible.
        assert!(!board.is_invisible_to("Alice", "Carol", false));
        // `seeFriendlyInvisibles == false` : l'allié ne voit plus l'invisible.
        board.team_mut("bleu").unwrap().see_friendly_invisibles = false;
        assert!(board.is_invisible_to("Alice", "Bob", true));
        // Entité sans équipe : invisible pour tous.
        assert!(board.is_invisible_to("inconnu", "Alice", true));
    }

    #[test]
    fn visibilite_nametag_et_message_de_mort() {
        let base = |name: &str, vis: Visibility| Team {
            name: name.to_string(),
            display_name: name.to_string(),
            nametag_visibility: vis,
            death_message_visibility: vis,
            ..Default::default()
        };
        let ally = Team {
            name: "bleu".to_string(),
            members: vec!["Alice".to_string(), "Bob".to_string()],
            ..Default::default()
        };
        let other = Team {
            name: "rouge".to_string(),
            members: vec!["Carol".to_string()],
            ..Default::default()
        };

        // Sans équipe : `visible` tel quel.
        assert!(name_tag_visible(None, None, true));
        assert!(!name_tag_visible(None, None, false));

        // ALWAYS / NEVER.
        let always = base("a", Visibility::Always);
        assert!(name_tag_visible(Some(&always), Some(&other), true));
        assert!(!name_tag_visible(Some(&always), Some(&other), false));
        let never = base("n", Visibility::Never);
        assert!(!name_tag_visible(Some(&never), Some(&never), true));
        assert!(!name_tag_visible(Some(&never), None, true));

        // HIDE_FOR_OTHER_TEAMS : même équipe (avec `seeFriendlyInvisibles`
        // pour un invisible), rien pour les autres ou sans équipe.
        // `isAlliedTo` compare le nom d'équipe : `hide_other` porte "bleu".
        let mut hide_other = Team {
            name: "bleu".to_string(),
            members: vec!["Alice".to_string(), "Bob".to_string()],
            nametag_visibility: Visibility::HideForOtherTeams,
            ..Default::default()
        };
        assert!(name_tag_visible(Some(&hide_other), Some(&ally), true));
        assert!(!name_tag_visible(Some(&hide_other), Some(&other), true));
        // Spectateur sans équipe (`team1 == null`) : repli sur `flag` (Java).
        assert!(name_tag_visible(Some(&hide_other), None, true));
        assert!(!name_tag_visible(Some(&hide_other), None, false));
        // Allié invisible : `canSeeFriendlyInvisibles(true)` rend le nom
        // visible même avec `visible = false` (formule Java exacte).
        assert!(name_tag_visible(Some(&hide_other), Some(&ally), false));
        hide_other.see_friendly_invisibles = false;
        assert!(!name_tag_visible(Some(&hide_other), Some(&ally), false));
        // Entité visible (`flag = true`) : `canSeeFriendlyInvisibles || flag`.
        assert!(name_tag_visible(Some(&hide_other), Some(&ally), true));

        // HIDE_FOR_OWN_TEAM : tout le monde sauf sa propre équipe.
        let hide_own = Team {
            name: "bleu".to_string(),
            members: vec!["Alice".to_string(), "Bob".to_string()],
            nametag_visibility: Visibility::HideForOwnTeam,
            ..Default::default()
        };
        assert!(!name_tag_visible(Some(&hide_own), Some(&ally), true));
        assert!(name_tag_visible(Some(&hide_own), Some(&other), true));
        assert!(name_tag_visible(Some(&hide_own), None, true));
        assert!(!name_tag_visible(Some(&hide_own), Some(&other), false));

        // Messages de mort.
        assert!(death_message_visible(None, None));
        assert!(death_message_visible(Some(&always), Some(&other)));
        assert!(!death_message_visible(Some(&never), Some(&never)));
        let dead_hide_other = Team {
            name: "bleu".to_string(),
            members: vec!["Alice".to_string()],
            death_message_visibility: Visibility::HideForOtherTeams,
            ..Default::default()
        };
        assert!(death_message_visible(Some(&dead_hide_other), Some(&ally)));
        assert!(!death_message_visible(Some(&dead_hide_other), Some(&other)));
        assert!(!death_message_visible(Some(&dead_hide_other), None));
        let dead_hide_own = Team {
            name: "bleu".to_string(),
            members: vec!["Alice".to_string()],
            death_message_visibility: Visibility::HideForOwnTeam,
            ..Default::default()
        };
        assert!(!death_message_visible(Some(&dead_hide_own), Some(&ally)));
        assert!(death_message_visible(Some(&dead_hide_own), Some(&other)));
        assert!(death_message_visible(Some(&dead_hide_own), None));

        // Méthodes `Scoreboard`.
        let mut board = Scoreboard::new();
        board.add_team(Team {
            members: vec!["Alice".to_string(), "Bob".to_string()],
            nametag_visibility: Visibility::HideForOwnTeam,
            death_message_visibility: Visibility::HideForOtherTeams,
            ..base("bleu", Visibility::Always)
        });
        board.add_team(Team {
            members: vec!["Carol".to_string()],
            ..base("rouge", Visibility::Always)
        });
        assert!(!board.name_tag_visible_to("Alice", "Bob", true));
        assert!(board.name_tag_visible_to("Alice", "Carol", true));
        assert!(board.death_message_visible_to("Alice", "Bob"));
        assert!(!board.death_message_visible_to("Alice", "Carol"));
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

    #[test]
    fn criteres_dynamiques_mort_et_kills() {
        let mut board = Scoreboard::new();
        assert!(board.add_objective("deaths", ScoreboardCriterion::DeathCount, "Deaths"));
        assert!(board.add_objective("kills", ScoreboardCriterion::TotalKillCount, "Kills"));
        assert!(board.add_objective("pkills", ScoreboardCriterion::PlayerKillCount, "PKills"));
        assert!(board.add_objective("tk_blue", ScoreboardCriterion::TeamKill("blue".into()), "TK"));
        assert!(board.add_objective("kbt_red", ScoreboardCriterion::KilledByTeam("red".into()), "KBT"));

        // Mort du joueur : deathCount uniquement.
        assert_eq!(board.on_player_death("Player"), 1);
        assert_eq!(board.get_score("deaths", "Player"), Some(1));
        assert_eq!(board.get_score("kills", "Player"), None);

        // Tueur dans l'équipe rouge, victime dans l'équipe bleue.
        board.add_team(Team {
            name: "rouge".into(),
            color: "red".into(),
            members: vec!["Tueur".into()],
            ..Default::default()
        });
        board.add_team(Team {
            name: "bleu".into(),
            color: "blue".into(),
            members: vec!["Victime".into()],
            ..Default::default()
        });
        assert_eq!(board.on_kill("Tueur", "Victime", true), 4);
        assert_eq!(board.get_score("kills", "Tueur"), Some(1));
        assert_eq!(board.get_score("pkills", "Tueur"), Some(1));
        assert_eq!(board.get_score("tk_blue", "Tueur"), Some(1));
        assert_eq!(board.get_score("kbt_red", "Victime"), Some(1));

        // Victime non-joueur sans équipe : totalKillCount du tueur + (le
        // tueur rouge ayant une couleur) killedByTeam.red pour la victime ;
        // pas de playerKillCount ni de teamkill (la victime n'a pas d'équipe).
        assert_eq!(board.on_kill("Tueur", "Zombie", false), 2);
        assert_eq!(board.get_score("kills", "Tueur"), Some(2));
        assert_eq!(board.get_score("pkills", "Tueur"), Some(1));
        assert_eq!(board.get_score("tk_blue", "Tueur"), Some(1));
        assert_eq!(board.get_score("kbt_red", "Zombie"), Some(1));

        // Tueur sans couleur d'équipe (RESET) : son total augmente et la
        // victime bleue lui donne toujours `teamkill.blue`, mais aucune
        // victime ne reçoit `killedByTeam` (couleur du tueur absente).
        board.add_team(Team {
            name: "neutre".into(),
            color: "".into(),
            members: vec!["SansCouleur".into()],
            ..Default::default()
        });
        assert_eq!(board.on_kill("SansCouleur", "Victime", false), 2);
        assert_eq!(board.get_score("kills", "SansCouleur"), Some(1));
        assert_eq!(board.get_score("tk_blue", "SansCouleur"), Some(1));
        assert_eq!(board.get_score("kbt_red", "Victime"), Some(1));
    }

    #[test]
    fn suivi_criteres_lecture_seule_et_changements() {
        let mut board = Scoreboard::new();
        assert!(board.add_objective("vie", ScoreboardCriterion::Health, "Vie"));
        assert!(board.add_objective("faim", ScoreboardCriterion::Food, "Faim"));
        assert!(board.add_objective("air", ScoreboardCriterion::Air, "Air"));
        assert!(board.add_objective("armure", ScoreboardCriterion::Armor, "Armure"));
        assert!(board.add_objective("xp", ScoreboardCriterion::Xp, "XP"));
        assert!(board.add_objective("niveau", ScoreboardCriterion::Level, "Niveau"));
        let mut tracker = ScoreboardCriteriaTracker::new();
        let mut values = PlayerCriteriaValues {
            health_absorption: 15.5,
            food: 18,
            air: 300,
            armor: 7,
            xp: 123,
            level: 4,
        };
        assert_eq!(tracker.update(&mut board, "Player", &values), 6);
        assert_eq!(board.get_score("vie", "Player"), Some(16), "Mth.ceil(15.5)");
        assert_eq!(board.get_score("faim", "Player"), Some(18));
        assert_eq!(board.get_score("air", "Player"), Some(300));
        assert_eq!(board.get_score("armure", "Player"), Some(7));
        assert_eq!(board.get_score("xp", "Player"), Some(123));
        assert_eq!(board.get_score("niveau", "Player"), Some(4));

        // Aucun changement : 0 mise à jour.
        assert_eq!(tracker.update(&mut board, "Player", &values), 0);

        // Seule la santé change.
        values.health_absorption = 8.0;
        assert_eq!(tracker.update(&mut board, "Player", &values), 1);
        assert_eq!(board.get_score("vie", "Player"), Some(8));
        assert_eq!(board.get_score("faim", "Player"), Some(18));

        // Réinitialisation (nouveau joueur) : toutes les valeurs repoussées.
        tracker.reset();
        values.food = 20;
        assert_eq!(tracker.update(&mut board, "Player", &values), 6);
        assert_eq!(board.get_score("faim", "Player"), Some(20));
    }

    /// `Entity.getTeamColor()` → RGB : couleur d'équipe connue, blanc par
    /// défaut (sans équipe ou `RESET`), inconnue → blanc.
    #[test]
    fn couleur_equipe_rgb_pour_silhouette_lumineuse() {
        assert_eq!(team_color_rgb(""), [1.0, 1.0, 1.0]);
        assert_eq!(team_color_rgb("reset"), [1.0, 1.0, 1.0]);
        assert_eq!(
            team_color_rgb("red"),
            [1.0, 85.0 / 255.0, 85.0 / 255.0]
        );
        assert_eq!(
            team_color_rgb("dark_blue"),
            [0.0, 0.0, 170.0 / 255.0]
        );
        assert_eq!(team_color_rgb("inconnue"), [1.0, 1.0, 1.0]);
    }

}
