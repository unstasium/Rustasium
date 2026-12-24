// world/bossbar.rs — Barres de boss personnalisées (`CustomBossEvents` /
// `CustomBossEvent`, 1.20.1).
//
// Portage fidèle du modèle serveur Vanilla :
//   - `server/bossevents/CustomBossEvents.java` : registre par identifiant
//     (`ResourceLocation`), création/retrait/énumération ;
//   - `server/bossevents/CustomBossEvent.java` : `name` (composant texte),
//     `color` (`BossBarColor.WHITE` par défaut), `overlay`
//     (`BossBarOverlay.PROGRESS` par défaut), `value` (0) / `max` (100),
//     `visible` (true), joueurs destinataires, et calcul de progression
//     `Mth.clamp((float)value / (float)max, 0.0F, 1.0F)` ;
//   - `server/level/ServerBossEvent.java` : un bar n'est diffusé qu'aux joueurs
//     de son ensemble et seulement s'il est visible.
//
// Écart documenté : le moteur n'a qu'un joueur local (pas de réseau) ; les
// destinataires sont identifiés par leur pseudo (`players`), et un bar est
// affiché au joueur local s'il est `visible` et que `players` le contient
// (équivalent de l'envoi `ClientboundBossEventPacket.createAddPacket`). Les
// barres sont un état runtime du `World`, non persistées dans les sauvegardes
// (consigne de la vague ; Vanilla les sérialise dans `level.dat`).

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::boss::{BossBarColor, BossBarOverlay, BossBarState};

/// Barre de boss personnalisée (`CustomBossEvent`).
#[derive(Debug, Clone, PartialEq)]
pub struct CustomBossBar {
    /// Identifiant `namespace:chemin` (`CustomBossEvent.getTextId`).
    pub id: String,
    /// Nom affiché, texte brut d'un composant (`BossEvent.getName`).
    pub name: String,
    /// Couleur (`BossEvent.BossBarColor`).
    pub color: BossBarColor,
    /// Style / découpes (`BossEvent.BossBarOverlay`).
    pub overlay: BossBarOverlay,
    /// Valeur entière (`CustomBossEvent.getValue`).
    pub value: i32,
    /// Maximum (`CustomBossEvent.getMax`, défaut 100).
    pub max: i32,
    /// Progression bornée `[0, 1]` (`ServerBossEvent.getProgress`).
    pub progress: f32,
    /// Visibilité (`ServerBossEvent.isVisible`).
    pub visible: bool,
    /// Joueurs destinataires (`CustomBossEvent.players`, ensemble de pseudos).
    pub players: BTreeSet<String>,
}

impl CustomBossBar {
    /// `new CustomBossEvent(id, name)` : blanc, `PROGRESS`, valeur 0,
    /// maximum 100, visible, aucun joueur, progression 0.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            color: BossBarColor::White,
            overlay: BossBarOverlay::Progress,
            value: 0,
            max: 100,
            progress: 0.0,
            visible: true,
            players: BTreeSet::new(),
        }
    }

    /// Nom d'affichage des messages de commande
    /// (`CustomBossEvent.getDisplayName` : `ComponentUtils.wrapInSquareBrackets`,
    /// la couleur étant portée par le style du composant).
    pub fn display_name(&self) -> String {
        format!("[{}]", self.name)
    }

    /// `CustomBossEvent.setProgress(Mth.clamp(value / max, 0.0F, 1.0F))` :
    /// la progression est toujours bornée à `[0, 1]`.
    pub fn set_progress(&mut self, progress: f32) {
        self.progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Recalcule la progression depuis `value` / `max` (`CustomBossEvent`).
    fn refresh_progress(&mut self) {
        let progress = if self.max > 0 {
            self.value as f32 / self.max as f32
        } else if self.value > 0 {
            // `value / 0.0F` → +Infinity, borné à 1.0.
            1.0
        } else {
            0.0
        };
        self.set_progress(progress);
    }

    /// `CustomBossEvent.setValue` : la valeur brute est conservée telle quelle
    /// (elle peut dépasser `max`), seule la progression est bornée.
    pub fn set_value(&mut self, value: i32) {
        self.value = value;
        self.refresh_progress();
    }

    /// `CustomBossEvent.setMax` : maximum modifié puis progression recalculée.
    pub fn set_max(&mut self, max: i32) {
        self.max = max;
        self.refresh_progress();
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn set_color(&mut self, color: BossBarColor) {
        self.color = color;
    }

    pub fn set_overlay(&mut self, overlay: BossBarOverlay) {
        self.overlay = overlay;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// `CustomBossEvent.addPlayer(ServerPlayer)` : vrai si le joueur a été
    /// ajouté (absent auparavant).
    pub fn add_player(&mut self, player: &str) -> bool {
        self.players.insert(player.to_string())
    }

    /// `CustomBossEvent.removePlayer(ServerPlayer)` : vrai si le joueur était
    /// présent.
    pub fn remove_player(&mut self, player: &str) -> bool {
        self.players.remove(player)
    }

    /// `CustomBossEvent.setPlayers(Collection<ServerPlayer>)` : remplace
    /// l'ensemble des destinataires ; renvoie vrai si un joueur a été ajouté ou
    /// retiré (faux = aucun changement, `commands.bossbar.set.players.unchanged`).
    pub fn set_players(&mut self, players: &[String]) -> bool {
        let next: BTreeSet<String> = players.iter().cloned().collect();
        if next == self.players {
            return false;
        }
        self.players = next;
        true
    }

    /// Liste triée des destinataires (pseudos « en ligne » du moteur).
    pub fn player_names(&self) -> Vec<String> {
        self.players.iter().cloned().collect()
    }

    /// Le bar est-il diffusé au joueur donné ? (`visible` + ensemble `players`).
    pub fn is_shown_to(&self, player: &str) -> bool {
        self.visible && self.players.contains(player)
    }

    /// État HUD (`ServerBossEvent` : propriétés de style/visibilité).
    pub fn state(&self) -> BossBarState {
        BossBarState {
            name: self.name.clone(),
            progress: self.progress,
            color: self.color,
            overlay: self.overlay,
            darken_screen: false,
            play_boss_music: false,
            create_world_fog: false,
            visible: self.visible,
        }
    }
}

/// Alias Java historique (`CustomBossEvent`).
pub type CustomBossEvent = CustomBossBar;

/// Registre des barres personnalisées (`CustomBossEvents`).
///
/// Indexé par identifiant canonique (`namespace:chemin`). `BTreeMap` donne un
/// ordre stable (création/énumération déterministes dans les messages et le HUD)
/// là où Vanilla utilise une `HashMap`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomBossBars {
    events: BTreeMap<String, CustomBossBar>,
}

impl CustomBossBars {
    pub fn new() -> Self {
        Self::default()
    }

    /// `CustomBossEvents.get(ResourceLocation)`.
    pub fn get(&self, id: &str) -> Option<&CustomBossBar> {
        self.events.get(id)
    }

    /// Variante mutable de [`Self::get`].
    pub fn get_mut(&mut self, id: &str) -> Option<&mut CustomBossBar> {
        self.events.get_mut(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.events.contains_key(id)
    }

    /// `CustomBossEvents.create` : faux si l'identifiant existe déjà
    /// (`commands.bossbar.create.failed`).
    pub fn create(&mut self, id: &str, name: impl Into<String>) -> bool {
        if self.events.contains_key(id) {
            return false;
        }
        self.events
            .insert(id.to_string(), CustomBossBar::new(id, name));
        true
    }

    /// `CustomBossEvents.remove` : renvoie la barre retirée.
    pub fn remove(&mut self, id: &str) -> Option<CustomBossBar> {
        self.events.remove(id)
    }

    /// `CustomBossEvents.getIds` (identifiants triés).
    pub fn ids(&self) -> Vec<String> {
        self.events.keys().cloned().collect()
    }

    /// `CustomBossEvents.getEvents` (ordre trié par identifiant).
    pub fn iter(&self) -> impl Iterator<Item = &CustomBossBar> {
        self.events.values()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Barres effectivement diffusées au joueur local, dans l'ordre du HUD :
    /// `visible` et présentes dans `players`.
    pub fn states_for_player(&self, player: &str) -> Vec<BossBarState> {
        self.events
            .values()
            .filter(|bar| bar.is_shown_to(player))
            .map(CustomBossBar::state)
            .collect()
    }
}

/// Alias Java historique (`CustomBossEvents`).
pub type CustomBossEvents = CustomBossBars;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_valeurs_par_defaut_vanilla() {
        let mut bars = CustomBossBars::new();
        assert!(bars.is_empty());
        assert!(bars.create("demo:bar", "Monstre"));
        assert!(!bars.create("demo:bar", "Autre"), "id déjà utilisé");

        let bar = bars.get("demo:bar").expect("barre créée");
        assert_eq!(bar.id, "demo:bar");
        assert_eq!(bar.name, "Monstre");
        assert_eq!(bar.display_name(), "[Monstre]");
        assert_eq!(bar.color, BossBarColor::White);
        assert_eq!(bar.overlay, BossBarOverlay::Progress);
        assert_eq!(bar.value, 0);
        assert_eq!(bar.max, 100);
        assert_eq!(bar.progress, 0.0);
        assert!(bar.visible);
        assert!(bar.players.is_empty());
        assert!(bars.contains("demo:bar"));
        assert_eq!(bars.ids(), vec!["demo:bar".to_string()]);
        assert_eq!(bars.len(), 1);
    }

    #[test]
    fn valeur_et_max_bornent_la_progression() {
        let mut bar = CustomBossBar::new("demo:bar", "Bar");
        bar.set_value(50);
        assert_eq!(bar.value, 50);
        assert_eq!(bar.progress, 0.5);
        bar.set_max(200);
        assert_eq!(bar.max, 200);
        assert_eq!(bar.progress, 0.25);
        // La valeur brute n'est pas bornée par Vanilla ; la progression l'est.
        bar.set_value(500);
        assert_eq!(bar.value, 500);
        assert_eq!(bar.progress, 1.0);
        bar.set_value(-10);
        assert_eq!(bar.value, -10);
        assert_eq!(bar.progress, 0.0);
        bar.set_progress(f32::NAN);
        assert_eq!(bar.progress, 0.0);
        bar.set_progress(2.0);
        assert_eq!(bar.progress, 1.0);
        // `setMax(0)` ne panique pas.
        bar.set_value(10);
        bar.set_max(0);
        assert_eq!(bar.max, 0);
        assert_eq!(bar.progress, 1.0);
        bar.set_value(0);
        assert_eq!(bar.progress, 0.0);
    }

    #[test]
    fn joueurs_et_diffusion_au_joueur_local() {
        let mut bars = CustomBossBars::new();
        bars.create("demo:bar", "Bar");

        {
            let bar = bars.get_mut("demo:bar").unwrap();
            assert!(!bar.is_shown_to("Player"), "aucun destinataire au départ");
            assert!(bar.add_player("Player"));
            assert!(!bar.add_player("Player"), "déjà présent");
            assert!(bar.is_shown_to("Player"));
            assert!(!bar.is_shown_to("Alex"));
            assert_eq!(bar.player_names(), vec!["Player".to_string()]);

            // `setPlayers` renvoie faux sans changement, vrai sinon.
            assert!(!bar.set_players(&["Player".to_string()]));
            assert!(bar.set_players(&[]));
            assert!(!bar.is_shown_to("Player"));
            assert!(bar.set_players(&["Player".to_string(), "Alex".to_string()]));
            assert_eq!(
                bar.player_names(),
                vec!["Alex".to_string(), "Player".to_string()]
            );
        }

        // visible=false masque le bar même pour un destinataire présent.
        bars.get_mut("demo:bar").unwrap().set_visible(false);
        assert!(!bars.get("demo:bar").unwrap().is_shown_to("Player"));
        assert!(bars.states_for_player("Player").is_empty());

        bars.get_mut("demo:bar").unwrap().set_visible(true);
        let states = bars.states_for_player("Player");
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].name, "Bar");
        assert_eq!(states[0].color, BossBarColor::White);
        assert_eq!(states[0].overlay, BossBarOverlay::Progress);
        assert_eq!(states[0].progress, 0.0);
        assert!(states[0].visible);
        assert!(bars.states_for_player("Inconnu").is_empty());

        {
            let bar = bars.get_mut("demo:bar").unwrap();
            assert!(bar.remove_player("Alex"));
            assert!(!bar.remove_player("Alex"));
            bar.set_name("Renommé");
            bar.set_color(BossBarColor::Red);
            bar.set_overlay(BossBarOverlay::Notched10);
            bar.set_value(30);
        }
        let state = bars.states_for_player("Player").remove(0);
        assert_eq!(state.name, "Renommé");
        assert_eq!(state.color, BossBarColor::Red);
        assert_eq!(state.overlay, BossBarOverlay::Notched10);
        assert_eq!(state.progress, 0.3);
        assert!(!state.darken_screen);
        assert!(!state.play_boss_music);
        assert!(!state.create_world_fog);

        assert!(bars.remove("demo:bar").is_some());
        assert!(bars.remove("demo:bar").is_none());
        assert!(bars.is_empty());
    }
}
