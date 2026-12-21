// entity/experience.rs — Expérience joueur (Vanilla 1.20.1).
//
// Modèle pur, prêt à être câblé dans `App`/le HUD : il ne référence aucun
// autre module du moteur et ne touche ni au rendu ni aux entités.
//
// Portage fidèle de `net.minecraft.world.entity.player.Player` :
//   - `getXpNeededForNextLevel` (Player.java l.1613) :
//       `level >= 30` → `112 + (level - 30) * 9`
//       `level >= 15` → `37 + (level - 15) * 5`
//       sinon         → `7 + level * 2`
//     (soit 2·level+7, 5·level−38 et 9·level−158 par branche) ;
//   - `giveExperiencePoints` (l.1558) : progression flottante `[0, 1)`, montée
//     et descente de niveau par report du reliquat (`experienceProgress`), total
//     borné à `[0, i32::MAX]` ;
//   - niveau toujours ≥ 0 (`giveExperienceLevels` borne à 0, l.1596).
//
// La quantité d'XP **totale** pour atteindre un niveau est la somme des
// `getXpNeededForNextLevel` des niveaux précédents (`Player.getXpNeededForLevel`
// des versions ultérieures), d'où les formes closes :
//   0..=16  : n² + 6n
//   17..=31 : (5n² − 81n + 720) / 2
//   ≥ 32    : (9n² − 325n + 4440) / 2

/// État d'expérience du joueur (miroir des trois champs Vanilla
/// `experienceLevel`, `experienceProgress` et `totalExperience`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Experience {
    /// Niveau courant (`experienceLevel`), toujours ≥ 0.
    pub level: i32,
    /// Progression vers le niveau suivant (`experienceProgress`), dans `[0, 1)`.
    pub progress: f32,
    /// XP totale accumulée (`totalExperience`), ≥ 0.
    pub total: i32,
}

impl Experience {
    /// `Player.getXpNeededForNextLevel` (Player.java l.1613) : XP nécessaire
    /// pour passer du niveau `level` au suivant. Un niveau négatif est traité
    /// comme 0 (Vanilla ne peut pas descendre sous 0).
    ///
    /// * `level < 16` → `2 * level + 7`
    /// * `16..=30`     → `5 * level - 38`
    /// * `level > 30`  → `9 * level - 158`
    pub fn xp_needed_for_next_level(level: i32) -> i32 {
        let level = level.max(0);
        if level >= 30 {
            112 + (level - 30) * 9
        } else if level >= 15 {
            37 + (level - 15) * 5
        } else {
            7 + level * 2
        }
    }

    /// XP **totale** nécessaire pour atteindre `level` depuis 0 (somme des
    /// `xp_needed_for_next_level(0..level)`).
    ///
    /// `total_xp_for_level(0) == 0`, `(1) == 7`, `(15) == 315`, `(30) == 1395`.
    pub fn total_xp_for_level(level: i32) -> i32 {
        let n = i128::from(level.max(0));
        let total = if n <= 16 {
            n * n + 6 * n
        } else if n <= 31 {
            (5 * n * n - 81 * n + 720) / 2
        } else {
            (9 * n * n - 325 * n + 4440) / 2
        };
        total.clamp(0, i128::from(i32::MAX)) as i32
    }

    /// Ajoute (ou retire, si `amount < 0`) des points d'expérience et retourne
    /// le nombre de **niveaux gagnés** (négatif en cas de perte).
    ///
    /// Reproduit `Player.giveExperiencePoints` : la progression est mise à jour
    /// avec le besoin du niveau courant, puis les dépassements sont reportés de
    /// niveau en niveau. À la descente sous le niveau 0, Vanilla remet
    /// `experienceLevel`, `experienceProgress` **et** `totalExperience` à 0
    /// (`giveExperienceLevels`, l.1596) ; c'est reproduit ici.
    pub fn add_points(&mut self, amount: i32) -> i32 {
        if amount == 0 {
            return 0;
        }
        let start_level = self.level.max(0);
        self.level = start_level;
        self.total = self.total.saturating_add(amount).max(0);

        let needed = Self::xp_needed_for_next_level(self.level);
        self.progress += amount as f32 / needed as f32;

        // Descente (`giveExperiencePoints`, première boucle).
        while self.progress < 0.0 {
            let overflow = self.progress * Self::xp_needed_for_next_level(self.level) as f32;
            if self.level > 0 {
                self.level -= 1;
                self.progress = 1.0 + overflow / Self::xp_needed_for_next_level(self.level) as f32;
            } else {
                self.level = 0;
                self.progress = 0.0;
                self.total = 0;
            }
        }

        // Montée (seconde boucle) : report du reliquat après chaque niveau.
        while self.progress >= 1.0 {
            self.progress =
                (self.progress - 1.0) * Self::xp_needed_for_next_level(self.level) as f32;
            self.level = self.level.saturating_add(1);
            self.progress /= Self::xp_needed_for_next_level(self.level) as f32;
        }

        self.level - start_level
    }

    /// Charge l'état sauvegardé (`XpLevel`, `XpP`, `XpTotal`) en normalisant
    /// les valeurs hors bornes : niveau et total ≥ 0, progression dans `[0, 1]`.
    pub fn set_from_java(&mut self, level: i32, progress: f32, total: i32) {
        self.level = level.max(0);
        self.progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.total = total.max(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getXpNeededForNextLevel` : valeurs exactes des trois branches.
    #[test]
    fn xp_necessaire_par_niveau() {
        assert_eq!(Experience::xp_needed_for_next_level(0), 7);
        assert_eq!(Experience::xp_needed_for_next_level(15), 37);
        assert_eq!(Experience::xp_needed_for_next_level(16), 42);
        assert_eq!(Experience::xp_needed_for_next_level(30), 112);
        assert_eq!(Experience::xp_needed_for_next_level(31), 121);
        // Niveau négatif : traité comme 0.
        assert_eq!(Experience::xp_needed_for_next_level(-5), 7);
    }

    /// Somme cumulée des besoins : cohérente avec la formule de niveau.
    #[test]
    fn total_xp_pour_un_niveau() {
        assert_eq!(Experience::total_xp_for_level(0), 0);
        assert_eq!(Experience::total_xp_for_level(1), 7);
        assert_eq!(Experience::total_xp_for_level(15), 315);
        assert_eq!(Experience::total_xp_for_level(16), 352);
        assert_eq!(Experience::total_xp_for_level(17), 394);
        assert_eq!(Experience::total_xp_for_level(30), 1395);
        assert_eq!(Experience::total_xp_for_level(31), 1507);
        assert_eq!(Experience::total_xp_for_level(32), 1628);
        assert_eq!(Experience::xp_needed_for_next_level(30), 112);
        // Forme close ≡ somme des besoins, y compris après 32.
        for level in 0..=100 {
            let somme: i32 = (0..level).map(Experience::xp_needed_for_next_level).sum();
            assert_eq!(
                Experience::total_xp_for_level(level),
                somme,
                "niveau {level}"
            );
        }
        assert_eq!(Experience::total_xp_for_level(-3), 0);
    }

    /// Montée de niveau exacte, y compris aux frontières 15→16 et 30→31.
    #[test]
    fn add_points_monte_les_niveaux() {
        let mut xp = Experience::default();
        assert_eq!(xp.add_points(7), 1);
        assert_eq!(xp.level, 1);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 7);

        // 9 XP pour le niveau 2 : on repart à 0.
        assert_eq!(xp.add_points(9), 1);
        assert_eq!(xp.level, 2);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 16);

        // 7 sur 11 : pas encore de niveau.
        assert_eq!(xp.add_points(7), 0);
        assert_eq!(xp.level, 2);
        assert!((xp.progress - 7.0 / 11.0).abs() < 1e-6);

        // 4 de plus : exactement 11 → niveau 3, progression 0.
        assert_eq!(xp.add_points(4), 1);
        assert_eq!(xp.level, 3);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 27);

        // Frontière 15 → 16 (37 XP).
        let mut xp = Experience::default();
        xp.set_from_java(15, 0.0, 315);
        assert_eq!(xp.add_points(37), 1);
        assert_eq!(xp.level, 16);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 352);
        // 42 XP pour 16 → 17.
        assert_eq!(xp.add_points(42), 1);
        assert_eq!(xp.level, 17);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 394);

        // Frontière 30 → 31 (112 XP), puis 31 → 32 (121 XP).
        let mut xp = Experience::default();
        xp.set_from_java(30, 0.0, 1395);
        assert_eq!(xp.add_points(112), 1);
        assert_eq!(xp.level, 31);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 1507);
        assert_eq!(xp.add_points(121), 1);
        assert_eq!(xp.level, 32);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 1628);

        // Un gros paquet franchit plusieurs niveaux d'un coup : 352 XP
        // correspondent exactement au total du niveau 16.
        let mut xp = Experience::default();
        assert_eq!(xp.add_points(352), 16, "0 → 16 en une fois");
        assert_eq!(xp.level, 16);
        // Le report f32 (comme Vanilla) laisse un résidu négligeable.
        assert!(xp.progress.abs() < 1e-5, "progress = {}", xp.progress);
        assert_eq!(xp.total, 352);
    }

    /// Retrait de points : le reliquat redescend correctement, et un retrait
    /// sous le niveau 0 remet tout à zéro (Vanilla `giveExperienceLevels`).
    #[test]
    fn add_points_negatifs_descendent_les_niveaux() {
        let mut xp = Experience::default();
        xp.set_from_java(1, 0.0, 7);
        assert_eq!(xp.add_points(-3), -1);
        assert_eq!(xp.level, 0);
        assert!((xp.progress - 4.0 / 7.0).abs() < 1e-6, "4 XP restants");
        assert_eq!(xp.total, 4);

        // Sous le niveau 0 : niveau, progression et total sont remis à 0.
        let mut xp = Experience::default();
        xp.set_from_java(0, 0.0, 10);
        assert_eq!(xp.add_points(-3), 0);
        assert_eq!(xp.level, 0);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 0);
    }

    /// `set_from_java` borne les valeurs chargées et ignore une progression NaN.
    #[test]
    fn set_from_java_normalise() {
        let mut xp = Experience::default();
        xp.set_from_java(-4, -0.5, -12);
        assert_eq!(xp.level, 0);
        assert_eq!(xp.progress, 0.0);
        assert_eq!(xp.total, 0);

        xp.set_from_java(12, 0.25, 123);
        assert_eq!(xp.level, 12);
        assert_eq!(xp.progress, 0.25);
        assert_eq!(xp.total, 123);

        xp.set_from_java(12, f32::NAN, 123);
        assert_eq!(xp.progress, 0.0);
        xp.set_from_java(12, 1.5, 123);
        assert_eq!(xp.progress, 1.0);
    }
}
