// minecraft_data/food_effects.rs - Effets de statut des aliments Vanilla 1.20.
//
// Table statique extraite de `Foods.java` (1.20.1) : chaque aliment expose ses
// `MobEffectInstance` (id, durée en **ticks**, amplificateur, probabilité).
// Les aliments sans effet renvoient un slice vide ; le lait ne donne aucun
// effet mais dissipe ceux en cours (`clears_effects`).
//
// Les effets du ragoût suspect (`suspicious_stew`) dépendent de la fleur
// utilisée et voyagent dans le tag NBT `Effects` de la pile
// (`ItemMeta::stew_effects`, recette spéciale `container::suspicious_stew`) :
// cette table statique renvoie un slice vide, les effets sont lus sur la pile.
//
// Aucune intégration avec `entity::hunger` : ce module ne modifie pas la faim,
// la saturation ni le comportement de consommation existant.

/// Effet de statut appliqué à la consommation d'un aliment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoodEffect {
    /// Id d'effet sans namespace (`hunger`, `poison`, `regeneration`…).
    pub id: &'static str,
    /// Durée en ticks (20 ticks = 1 seconde).
    pub duration: i32,
    /// Amplificateur Vanilla (0 = niveau I).
    pub amplifier: i32,
    /// Probabilité d'application (0.0..=1.0).
    pub chance: f32,
}

// Constantes Vanilla (durées en ticks).
const TICKS_5S: i32 = 100;
const TICKS_15S: i32 = 300;
const TICKS_20S: i32 = 400;
const TICKS_30S: i32 = 600;
const TICKS_60S: i32 = 1200;
const TICKS_2MIN: i32 = 2400;
const TICKS_5MIN: i32 = 6000;

const ROTTEN_FLESH: &[FoodEffect] = &[FoodEffect {
    id: "hunger",
    duration: TICKS_30S,
    amplifier: 0,
    chance: 0.8,
}];

const SPIDER_EYE: &[FoodEffect] = &[FoodEffect {
    id: "poison",
    duration: TICKS_5S,
    amplifier: 0,
    chance: 1.0,
}];

const PUFFERFISH: &[FoodEffect] = &[
    FoodEffect {
        id: "hunger",
        duration: TICKS_15S,
        amplifier: 2,
        chance: 1.0,
    },
    FoodEffect {
        id: "nausea",
        duration: TICKS_15S,
        amplifier: 0,
        chance: 1.0,
    },
    FoodEffect {
        id: "poison",
        duration: TICKS_60S,
        amplifier: 1,
        chance: 1.0,
    },
];

const CHICKEN: &[FoodEffect] = &[FoodEffect {
    id: "hunger",
    duration: TICKS_30S,
    amplifier: 0,
    chance: 0.3,
}];

const GOLDEN_APPLE: &[FoodEffect] = &[
    FoodEffect {
        id: "regeneration",
        duration: TICKS_5S,
        amplifier: 1,
        chance: 1.0,
    },
    FoodEffect {
        id: "absorption",
        duration: TICKS_2MIN,
        amplifier: 0,
        chance: 1.0,
    },
];

const ENCHANTED_GOLDEN_APPLE: &[FoodEffect] = &[
    FoodEffect {
        id: "regeneration",
        duration: TICKS_20S,
        amplifier: 1,
        chance: 1.0,
    },
    FoodEffect {
        id: "absorption",
        duration: TICKS_2MIN,
        amplifier: 3,
        chance: 1.0,
    },
    FoodEffect {
        id: "resistance",
        duration: TICKS_5MIN,
        amplifier: 0,
        chance: 1.0,
    },
    FoodEffect {
        id: "fire_resistance",
        duration: TICKS_5MIN,
        amplifier: 0,
        chance: 1.0,
    },
];

const POISONOUS_POTATO: &[FoodEffect] = &[FoodEffect {
    id: "poison",
    duration: TICKS_5S,
    amplifier: 0,
    chance: 0.6,
}];

const NO_EFFECTS: &[FoodEffect] = &[];

/// Effets de statut d'un aliment Vanilla (`"apple"`, `"minecraft:apple"`).
/// Renvoie un slice vide pour un aliment sans effet **ou inconnu**.
pub fn food_effects(food: &str) -> &'static [FoodEffect] {
    match normalize(food) {
        "rotten_flesh" => ROTTEN_FLESH,
        "spider_eye" => SPIDER_EYE,
        "pufferfish" => PUFFERFISH,
        "chicken" => CHICKEN,
        "golden_apple" => GOLDEN_APPLE,
        "enchanted_golden_apple" => ENCHANTED_GOLDEN_APPLE,
        "poisonous_potato" => POISONOUS_POTATO,
        // Effets aléatoires non modélisés.
        "suspicious_stew" => NO_EFFECTS,
        "honey_bottle" => NO_EFFECTS,
        "milk" | "milk_bucket" => NO_EFFECTS,
        _ => NO_EFFECTS,
    }
}

/// Vrai si l'aliment dissipe tous les effets actifs (lait Vanilla).
pub fn clears_effects(food: &str) -> bool {
    matches!(normalize(food), "milk" | "milk_bucket")
}

fn normalize(food: &str) -> &str {
    food.strip_prefix("minecraft:").unwrap_or(food)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect<'a>(effects: &'a [FoodEffect], id: &str) -> &'a FoodEffect {
        effects
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("effet {id} manquant"))
    }

    fn assert_effect(fx: &FoodEffect, id: &str, duration: i32, amplifier: i32, chance: f32) {
        assert_eq!(fx.id, id);
        assert_eq!(fx.duration, duration, "{id} : durée (ticks)");
        assert_eq!(fx.amplifier, amplifier, "{id} : amplificateur");
        assert!(
            (fx.chance - chance).abs() < 1e-6,
            "{id} : chance {} != {}",
            fx.chance,
            chance
        );
    }

    #[test]
    fn rotten_flesh_hunger_80_pourcent_30s() {
        let fx = food_effects("rotten_flesh");
        assert_eq!(fx.len(), 1);
        assert_effect(&fx[0], "hunger", 600, 0, 0.8);
    }

    #[test]
    fn spider_eye_poison_100_pourcent_5s() {
        let fx = food_effects("spider_eye");
        assert_eq!(fx.len(), 1);
        assert_effect(&fx[0], "poison", 100, 0, 1.0);
    }

    #[test]
    fn pufferfish_poison_nausea_hunger() {
        let fx = food_effects("pufferfish");
        assert_eq!(fx.len(), 3);
        assert_effect(effect(fx, "poison"), "poison", 1200, 1, 1.0);
        assert_effect(effect(fx, "nausea"), "nausea", 300, 0, 1.0);
        assert_effect(effect(fx, "hunger"), "hunger", 300, 2, 1.0);
    }

    #[test]
    fn chicken_hunger_30_pourcent_30s() {
        let fx = food_effects("chicken");
        assert_eq!(fx.len(), 1);
        assert_effect(&fx[0], "hunger", 600, 0, 0.3);
    }

    #[test]
    fn golden_apple_regeneration_et_absorption() {
        let fx = food_effects("golden_apple");
        assert_eq!(fx.len(), 2);
        assert_effect(effect(fx, "regeneration"), "regeneration", 100, 1, 1.0);
        assert_effect(effect(fx, "absorption"), "absorption", 2400, 0, 1.0);
    }

    #[test]
    fn enchanted_golden_apple_quatre_effets() {
        let fx = food_effects("enchanted_golden_apple");
        assert_eq!(fx.len(), 4);
        assert_effect(effect(fx, "regeneration"), "regeneration", 400, 1, 1.0);
        assert_effect(effect(fx, "absorption"), "absorption", 2400, 3, 1.0);
        assert_effect(effect(fx, "resistance"), "resistance", 6000, 0, 1.0);
        assert_effect(
            effect(fx, "fire_resistance"),
            "fire_resistance",
            6000,
            0,
            1.0,
        );
    }

    #[test]
    fn poisonous_potato_poison_60_pourcent() {
        let fx = food_effects("poisonous_potato");
        assert_eq!(fx.len(), 1);
        assert_effect(effect(fx, "poison"), "poison", 100, 0, 0.6);
    }

    #[test]
    fn aliments_sans_effets_et_inconnus() {
        assert!(food_effects("suspicious_stew").is_empty());
        assert!(food_effects("honey_bottle").is_empty());
        assert!(food_effects("milk").is_empty());
        assert!(food_effects("milk_bucket").is_empty());
        assert!(food_effects("apple").is_empty());
        assert!(food_effects("aliment_totalement_inconnu").is_empty());
        assert!(!clears_effects("apple"));
        assert!(!clears_effects("honey_bottle"));
        assert!(!clears_effects("aliment_totalement_inconnu"));
    }

    #[test]
    fn lait_dissipe_les_effets() {
        assert!(clears_effects("milk"));
        assert!(clears_effects("milk_bucket"));
        assert!(clears_effects("minecraft:milk"));
    }

    #[test]
    fn namespace_accepte() {
        let fx = food_effects("minecraft:rotten_flesh");
        assert_eq!(fx.len(), 1);
        assert_eq!(fx[0].id, "hunger");
    }

    #[test]
    fn chances_dans_intervalle_valide() {
        for food in [
            "rotten_flesh",
            "spider_eye",
            "pufferfish",
            "chicken",
            "golden_apple",
            "enchanted_golden_apple",
            "poisonous_potato",
        ] {
            for fx in food_effects(food) {
                assert!(fx.duration > 0, "{food}: durée positive");
                assert!((0.0..=1.0).contains(&fx.chance), "{food}: chance valide");
            }
        }
    }
}
