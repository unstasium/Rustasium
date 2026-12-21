// app/click_misc/statistics.rs - clics de l'ecran Statistics.
use crate::*;

impl App {
    pub(super) fn on_click_statistics(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = statistics::stats_layout(gw, gh, scale);
        let tabs =
            statistics::tabs_enabled(&statistics::snapshot(), self.worlds.java_stats.as_ref());
        if menu::hit(l.done, mx, my) {
            self.game_state = GameState::Paused;
        } else if menu::hit(l.general, mx, my) {
            self.stats_tab = 0;
            self.stats_scroll = 0.0;
        } else if menu::hit(l.items, mx, my) && tabs[1] {
            // `StatsScreen.initButtons` grise Items/Mobs quand leur liste est
            // vide : un bouton inactif ne change pas d'onglet.
            self.stats_tab = 1;
            self.stats_scroll = 0.0;
        } else if menu::hit(l.mobs, mx, my) && tabs[2] {
            self.stats_tab = 2;
            self.stats_scroll = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// `StatsScreen.initButtons` : Items/Mobs désactivés si leur liste est
    /// vide ; le clic ne change pas l'onglet courant.
    #[test]
    fn onglets_vides_non_cliquables() {
        let mut app = test_app();
        app.game_state = GameState::Statistics;
        app.worlds.java_stats = Some(crate::world::java_stats::JavaStats::default());
        app.stats_tab = 0;
        let l = statistics::stats_layout(320.0, 240.0, 1.0);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);

        let (ix, iy) = center(l.items);
        app.on_click_statistics(ix, iy, 1.0, 320.0, 240.0);
        assert_eq!(app.stats_tab, 0, "Items vide : onglet inchangé");
        let (mx, my) = center(l.mobs);
        app.on_click_statistics(mx, my, 1.0, 320.0, 240.0);
        assert_eq!(app.stats_tab, 0, "Mobs vide : onglet inchangé");

        // Une statistique Java non nulle active l'onglet correspondant.
        let mut stats = crate::world::java_stats::JavaStats::default();
        stats.picked_up.insert("minecraft:stone".to_string(), 1);
        stats.killed.insert("minecraft:zombie".to_string(), 1);
        app.worlds.java_stats = Some(stats);
        let (ix, iy) = center(l.items);
        app.on_click_statistics(ix, iy, 1.0, 320.0, 240.0);
        assert_eq!(app.stats_tab, 1);
        let (mx, my) = center(l.mobs);
        app.on_click_statistics(mx, my, 1.0, 320.0, 240.0);
        assert_eq!(app.stats_tab, 2);
    }
}
