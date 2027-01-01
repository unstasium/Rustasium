// entity/hunger.rs — Faim, saturation et exhaustion du joueur (lot « faim »).
//
// Port **exact** de la boucle de survie Vanilla 1.20.1 (MCP-Reborn) :
//   - `FoodData.java` (l.10-129) : `foodLevel`/`saturationLevel`/`exhaustionLevel`,
//     `tickTimer`, `eat(nutrition, saturationModifier)`, `addExhaustion`
//     (plafond 40) et `tick(Player)` (régén rapide/lente, famine) ;
//   - `FoodConstants.java` : toutes les constantes (20, 5, 4, 80, 10, 18, 0,
//     6, 0.05, 0.2, 0.005, 0.1…) ;
//   - `Foods.java` (l.7-46) : table complète des 40 `FoodProperties` ;
//   - `Items.java` (l.780-1194) : rattachement item ↔ `Foods.*` ;
//   - `Player.java` : `causeFoodExhaustion` (l.1621, no-op si invulnérable),
//     sprint au sol (`checkMovementStatistics`, l.1410), saut
//     (`jumpFromGround`, l.1355-1362), minage (`FoodConstants.EXHAUSTION_MINE`),
//     dégâts (`actuallyHurt`, l.896 : `damageSource.getFoodExhaustion()`) ;
//   - `Player.canEat` (l.1638) : `invulnerable || alwaysEat || needsFood()`.
//
// Comportements liés portés **ailleurs** (ce module fournit les données) :
//   - effets de `FoodProperties.effects` à la consommation
//     (`LivingEntity.addEatEffect`, l.3211-3219 : `random.nextFloat() <
//     chance`) — table `minecraft_data::food_effects` appliquée par
//     `app::gameplay::finish_eating` avec les durées/amplificateurs/
//     probabilités de `Foods.java` ;
//   - restes de conteneur (`ItemStack.finishUsingItem` → sous-classes) :
//     `BowlFoodItem` → bol, `HoneyBottleItem` → fiole, `MilkBucketItem` →
//     seau (`app::gameplay::finish_eating`) ;
//   - gâteau : pas de `FoodProperties` dans `Foods.java` — `CakeBlock.use`/
//     `eat` (`FoodData.eat(2, 0.1F)`, `BITES` 0..6, 7 bouchées) est porté par
//     `app::gameplay::use_cake` / `use_candle_cake` ;
//   - sons de repas (`LivingEntity.triggerItemUseEffects` l.2916-2930,
//     `LivingEntity.eat` l.3197-3208, `Player.eat` l.1949 : rot) —
//     `app::gameplay` (`item.*`, `entity.player.burp`).
//
// Écarts **documentés** (aucune invention) :
//   - la régénération de faim en Peaceful est portée par
//     [`FoodData::tick_peaceful`] (`Player.aiStep` l.484-485) ; la formule
//     Vanilla est `setFoodLevel(getFoodLevel() + 1)` **sans saturation** (la
//     mention « et saturation associée » de la consigne du lot ne correspond à
//     aucune ligne de 1.20.1 : la source Java n'ajoute pas de saturation) ;
//   - la moitié **santé** du même bloc `Player.aiStep` (l.480-481 :
//     `getHealth() < getMaxHealth() && tickCount % 20 == 0` → `heal(1.0F)`)
//     est portée par `PlayerHealth::tick_survival` (`entity::health`) avant
//     `FoodData.tick`, avec la même garde Peaceful + `naturalRegeneration` ;
//   - `Item.getCraftingRemainingItem` (reste de **crafting**, ex. : seau
//     vide dans une recette) n'est pas lié à la consommation : porté par le
//     lot crafts ;
//   - les sons de repas et les 16 éclats d'item de fin
//     (`completeUsingItem` → `triggerItemUseEffects(useItem, 16)`, puis
//     `LivingEntity.eat` et rot `Player.eat`) sont joués par
//     `app::gameplay::finish_eating` : son de consommation à
//     `completeUsingItem`, puis son de repas + rot à la fin ; les éclats de
//     fin (16) s'ajoutent aux 5 éclats périodiques de `onUseTick`. Écart
//     restant : l'éclat de 16 particules de fin n'est pas doublé d'un tirage
//     de particules supplémentaire côté `spawnItemParticles` (mêmes bornes).

/// Faim maximale (`FoodConstants.MAX_FOOD`).
pub const MAX_FOOD: i32 = 20;
/// Saturation maximale (`FoodConstants.MAX_SATURATION`).
pub const MAX_SATURATION: f32 = 20.0;
/// Saturation d'un joueur neuf (`FoodConstants.START_SATURATION`).
pub const START_SATURATION: f32 = 5.0;
/// Exhaustion déclenchant une perte (`FoodConstants.EXHAUSTION_DROP`).
pub const EXHAUSTION_DROP: f32 = 4.0;
/// Plafond d'exhaustion (`FoodData.addExhaustion` : `min(x + n, 40)`).
pub const MAX_EXHAUSTION: f32 = 40.0;
/// Intervalle de régénération lente, en ticks (`FoodConstants.HEALTH_TICK_COUNT`).
pub const HEALTH_TICK_COUNT: i32 = 80;
/// Intervalle de régénération rapide (`FoodConstants.HEALTH_TICK_COUNT_SATURATED`).
pub const HEALTH_TICK_COUNT_SATURATED: i32 = 10;
/// Faim minimale pour la régénération lente (`FoodConstants.HEAL_LEVEL`).
pub const HEAL_LEVEL: i32 = 18;
/// Faim de famine (`FoodConstants.STARVE_LEVEL`).
pub const STARVE_LEVEL: i32 = 0;
/// Exhaustion d'une régénération (`FoodConstants.EXHAUSTION_HEAL`).
pub const EXHAUSTION_HEAL: f32 = 6.0;
/// Exhaustion d'un saut (`FoodConstants.EXHAUSTION_JUMP`).
pub const EXHAUSTION_JUMP: f32 = 0.05;
/// Exhaustion d'un saut en sprint (`FoodConstants.EXHAUSTION_SPRINT_JUMP`).
pub const EXHAUSTION_SPRINT_JUMP: f32 = 0.2;
/// Exhaustion d'un bloc miné (`FoodConstants.EXHAUSTION_MINE`).
pub const EXHAUSTION_MINE: f32 = 0.005;
/// Exhaustion par mètre sprinté (`FoodConstants.EXHAUSTION_SPRINT`).
pub const EXHAUSTION_SPRINT: f32 = 0.1;
/// Exhaustion des dégâts de mob/attaque (`DamageTypes.MOB_ATTACK` : 0.1).
pub const EXHAUSTION_DAMAGE: f32 = 0.1;
/// Cadence de la montée de faim en Peaceful (`Player.aiStep` l.484 :
/// `tickCount % 10 == 0`).
pub const PEACEFUL_FOOD_INTERVAL: u64 = 10;
/// Cadence du soin de 1 PV en Peaceful (`Player.aiStep` l.480 :
/// `tickCount % 20 == 0`), appliqué par `PlayerHealth::tick_survival`.
pub const PEACEFUL_HEAL_INTERVAL: u64 = 20;

/// Difficulté du monde (`Difficulty`, indices Vanilla 0..3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    /// Depuis l'indice de `saves::WorldSave.difficulty` (0 = Peaceful).
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Peaceful,
            1 => Self::Easy,
            2 => Self::Normal,
            _ => Self::Hard,
        }
    }
}

/// `FoodProperties.java` d'un item mangeable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodProperties {
    /// Points de faim rendus (`FoodProperties.getNutrition`).
    pub nutrition: i32,
    /// Modificateur de saturation (`FoodProperties.getSaturationModifier`).
    pub saturation_modifier: f32,
    /// Viande (`FoodProperties.isMeat`).
    pub is_meat: bool,
    /// Mangeable même rassasié (`canAlwaysEat` : pomme dorée, chorus…).
    pub can_always_eat: bool,
    /// Consommation rapide 16 ticks au lieu de 32 (`isFastFood` : kelp séché).
    pub fast_food: bool,
}

/// Table complète `Foods.java` (l.7-46) ↔ `Items.java` (l.780-1194).
///
/// `(nom d'item, nutrition, saturationModifier, meat, alwaysEat, fastFood)` —
/// 40 aliments, exactement les `FoodProperties` du code source (les
/// `effects` de `FoodProperties` sont dans `minecraft_data::food_effects`,
/// les restes de conteneur et le gâteau sont traités à la consommation —
/// voir la tête de module).
pub const FOODS: &[(&str, i32, f32, bool, bool, bool)] = &[
    ("apple", 4, 0.3, false, false, false),
    ("baked_potato", 5, 0.6, false, false, false),
    ("beef", 3, 0.3, true, false, false),
    ("beetroot", 1, 0.6, false, false, false),
    ("beetroot_soup", 6, 0.6, false, false, false),
    ("bread", 5, 0.6, false, false, false),
    ("carrot", 3, 0.6, false, false, false),
    ("chicken", 2, 0.3, true, false, false),
    ("chorus_fruit", 4, 0.3, false, true, false),
    ("cod", 2, 0.1, false, false, false),
    ("cooked_beef", 8, 0.8, true, false, false),
    ("cooked_chicken", 6, 0.6, true, false, false),
    ("cooked_cod", 5, 0.6, false, false, false),
    ("cooked_mutton", 6, 0.8, true, false, false),
    ("cooked_porkchop", 8, 0.8, true, false, false),
    ("cooked_rabbit", 5, 0.6, true, false, false),
    ("cooked_salmon", 6, 0.8, false, false, false),
    ("cookie", 2, 0.1, false, false, false),
    ("dried_kelp", 1, 0.3, false, false, true),
    ("enchanted_golden_apple", 4, 1.2, false, true, false),
    ("golden_apple", 4, 1.2, false, true, false),
    ("golden_carrot", 6, 1.2, false, false, false),
    ("honey_bottle", 6, 0.1, false, false, false),
    ("melon_slice", 2, 0.3, false, false, false),
    ("mushroom_stew", 6, 0.6, false, false, false),
    ("mutton", 2, 0.3, true, false, false),
    ("poisonous_potato", 2, 0.3, false, false, false),
    ("porkchop", 3, 0.3, true, false, false),
    ("potato", 1, 0.3, false, false, false),
    ("pufferfish", 1, 0.1, false, false, false),
    ("pumpkin_pie", 8, 0.3, false, false, false),
    ("rabbit", 3, 0.3, true, false, false),
    ("rabbit_stew", 10, 0.6, false, false, false),
    ("rotten_flesh", 4, 0.1, true, false, false),
    ("salmon", 2, 0.1, false, false, false),
    ("spider_eye", 2, 0.8, false, false, false),
    ("suspicious_stew", 6, 0.6, false, true, false),
    ("sweet_berries", 2, 0.1, false, false, false),
    ("glow_berries", 2, 0.1, false, false, false),
    ("tropical_fish", 1, 0.1, false, false, false),
];

/// `FoodProperties` d'un nom d'item (`Foods.java`), `None` si non mangeable.
pub fn food_properties(name: &str) -> Option<FoodProperties> {
    FOODS.iter().find(|f| f.0 == name).map(|f| FoodProperties {
        nutrition: f.1,
        saturation_modifier: f.2,
        is_meat: f.3,
        can_always_eat: f.4,
        fast_food: f.5,
    })
}

/// `FoodProperties` d'une pile d'**item pur** (`ItemStack.isEdible` +
/// `Item.getFoodProperties`). Les piles de **bloc** ne sont jamais mangeables,
/// même quand l'id numérique coïncide avec celui d'un item (registres
/// d'items et de blocs distincts).
pub fn food_properties_for_stack(stack: &crate::inventory::ItemStack) -> Option<FoodProperties> {
    if !stack.item {
        return None;
    }
    let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
    food_properties(name)
}

/// Résultat d'un tick de `FoodData` — appliqué à la vie par l'appelant
/// (`entity::health::PlayerHealth::tick_survival`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FoodTickOutcome {
    /// Rien à appliquer.
    None,
    /// Soin de la régénération naturelle (`Player.heal`).
    Heal(f32),
    /// Dégât de famine 1 PV (`Player.hurt(starve, 1)`).
    Starve,
}

/// Consommation en cours (`LivingEntity.useItem` / `useItemRemaining`) :
/// item tenu au démarrage et ticks restants (32, 16 si `fastFood`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemUse {
    /// Id de l'item tenu (`ItemStack.id`).
    pub item_id: u16,
    /// `ItemStack.item` (id d'item pur, pas de bloc).
    pub is_item: bool,
    /// Ticks restants avant `completeUsingItem` (`useItemRemaining`).
    pub remaining: i32,
    /// `ItemStack.getUseDuration()` au démarrage (32/16 comestibles, 72000
    /// arc/bouclier, 1200 longue-vue, 28 arbalète…). Lu par l'animation de la
    /// main (`ItemInHandRenderer`) et non par la consommation.
    pub duration: i32,
}

/// Faim du joueur — port direct de `FoodData.java`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodData {
    /// Niveau de faim 0..20 (`foodLevel`).
    food_level: i32,
    /// Saturation 0..foodLevel (`saturationLevel`).
    saturation_level: f32,
    /// Exhaustion accumulée 0..40 (`exhaustionLevel`).
    exhaustion_level: f32,
    /// Minuteur partagé régén/famine (`tickTimer`).
    tick_timer: i32,
    /// Dernier niveau observé (`lastFoodLevel`, HUD/animation).
    last_food_level: i32,
}

impl Default for FoodData {
    fn default() -> Self {
        Self::new()
    }
}

impl FoodData {
    /// Joueur neuf : faim 20, saturation 5 (`FoodData` constructeur).
    pub fn new() -> Self {
        Self {
            food_level: MAX_FOOD,
            saturation_level: START_SATURATION,
            exhaustion_level: 0.0,
            tick_timer: 0,
            last_food_level: MAX_FOOD,
        }
    }

    /// `FoodData.eat(nutrition, saturationModifier)` (l.21-24) — borné à 20 en
    /// faim et au niveau de faim en saturation.
    pub fn eat(&mut self, nutrition: i32, saturation_modifier: f32) {
        self.food_level = (nutrition + self.food_level).min(MAX_FOOD);
        self.saturation_level = (self.saturation_level
            + nutrition as f32 * saturation_modifier * 2.0)
            .min(self.food_level as f32);
    }

    /// `FoodData.addExhaustion` (l.106-108) : plafonné à 40.
    pub fn add_exhaustion(&mut self, amount: f32) {
        self.exhaustion_level = (self.exhaustion_level + amount).min(MAX_EXHAUSTION);
    }

    /// `FoodData.tick(Player)` (l.34-75) — la règle `naturalRegeneration` et la
    /// difficulté sont fournies par l'appelant (l'`App` les détient).
    ///
    /// `is_hurt` = `Player.isHurt()` ; `health` sert à la condition de famine
    /// (`health > 10 || HARD || (health > 1 && NORMAL)`).
    pub fn tick(
        &mut self,
        is_hurt: bool,
        difficulty: Difficulty,
        natural_regeneration: bool,
        health: f32,
    ) -> FoodTickOutcome {
        self.last_food_level = self.food_level;
        if self.exhaustion_level > EXHAUSTION_DROP {
            self.exhaustion_level -= EXHAUSTION_DROP;
            if self.saturation_level > 0.0 {
                self.saturation_level = (self.saturation_level - 1.0).max(0.0);
            } else if difficulty != Difficulty::Peaceful {
                self.food_level = (self.food_level - 1).max(0);
            }
        }

        if natural_regeneration
            && self.saturation_level > 0.0
            && is_hurt
            && self.food_level >= MAX_FOOD
        {
            // Régénération rapide : 1 PV / 10 ticks, coût = min(saturation, 6).
            self.tick_timer += 1;
            if self.tick_timer >= HEALTH_TICK_COUNT_SATURATED {
                let f = self.saturation_level.min(EXHAUSTION_HEAL);
                self.add_exhaustion(f);
                self.tick_timer = 0;
                return FoodTickOutcome::Heal(f / 6.0);
            }
        } else if natural_regeneration && self.food_level >= HEAL_LEVEL && is_hurt {
            // Régénération lente : 1 PV / 80 ticks, coût 6.
            self.tick_timer += 1;
            if self.tick_timer >= HEALTH_TICK_COUNT {
                self.add_exhaustion(EXHAUSTION_HEAL);
                self.tick_timer = 0;
                return FoodTickOutcome::Heal(1.0);
            }
        } else if self.food_level <= STARVE_LEVEL {
            // Famine : 1 dégât / 80 ticks (selon la difficulté).
            self.tick_timer += 1;
            if self.tick_timer >= HEALTH_TICK_COUNT {
                self.tick_timer = 0;
                if health > 10.0
                    || difficulty == Difficulty::Hard
                    || (health > 1.0 && difficulty == Difficulty::Normal)
                {
                    return FoodTickOutcome::Starve;
                }
            }
        } else {
            self.tick_timer = 0;
        }
        FoodTickOutcome::None
    }

    /// Bloc **faim** de `Player.aiStep` (Player.java l.479-487) en Peaceful :
    /// `difficulty == PEACEFUL && RULE_NATURAL_REGENERATION`, puis
    /// `foodData.needsFood() && tickCount % 10 == 0` →
    /// `setFoodLevel(getFoodLevel() + 1)` (l.484-485).
    ///
    /// Appelé **avant** `FoodData.tick` dans le même tick (`Player.tick` :
    /// `super.tick()` → `aiStep` l.236, puis `foodData.tick` l.244) ; le
    /// `tick_count` est celui de l'entité (`Entity.tickCount`, incrémenté par
    /// `ServerLevel.tickNonPassenger` avant `tick()`).
    ///
    /// Retourne vrai si la faim a monté. La formule Java n'ajoute **aucune
    /// saturation** (`setFoodLevel` nu) ; la moitié **santé** du même bloc
    /// (`heal(1.0F)` tous les `PEACEFUL_HEAL_INTERVAL` ticks) est appliquée
    /// par `PlayerHealth::tick_survival` (`entity::health`).
    pub fn tick_peaceful(
        &mut self,
        difficulty: Difficulty,
        natural_regeneration: bool,
        tick_count: u64,
    ) -> bool {
        if difficulty != Difficulty::Peaceful || !natural_regeneration {
            return false;
        }
        if self.needs_food() && tick_count % PEACEFUL_FOOD_INTERVAL == 0 {
            // `setFoodLevel(getFoodLevel() + 1)` — `needsFood` garantit < 20.
            self.food_level += 1;
            return true;
        }
        false
    }

    /// `FoodData.getFoodLevel`.
    pub fn food_level(&self) -> i32 {
        self.food_level
    }

    /// `FoodData.getLastFoodLevel`.
    pub fn last_food_level(&self) -> i32 {
        self.last_food_level
    }

    /// `FoodData.needsFood` : faim < 20 (`Player.canEat`).
    pub fn needs_food(&self) -> bool {
        self.food_level < MAX_FOOD
    }

    /// `FoodData.getSaturationLevel`.
    pub fn saturation_level(&self) -> f32 {
        self.saturation_level
    }

    /// `FoodData.getExhaustionLevel`.
    pub fn exhaustion_level(&self) -> f32 {
        self.exhaustion_level
    }

    /// `FoodData.tickTimer` (minuteur partagé régénération / famine).
    pub fn tick_timer(&self) -> i32 {
        self.tick_timer
    }

    /// Restaure `FoodData.tickTimer` (sauvegarde persistante, commandes).
    pub fn set_tick_timer(&mut self, ticks: i32) {
        self.tick_timer = ticks.max(0);
    }

    /// Restaure `FoodData.lastFoodLevel` (HUD / animation).
    pub fn set_last_food_level(&mut self, level: i32) {
        self.last_food_level = level.clamp(0, MAX_FOOD);
    }

    /// `FoodData.setFoodLevel` (commandes, tests, NBT).
    pub fn set_food_level(&mut self, level: i32) {
        self.food_level = level.clamp(0, MAX_FOOD);
    }

    /// `FoodData.setSaturation` (commandes, tests, NBT).
    pub fn set_saturation(&mut self, saturation: f32) {
        self.saturation_level = saturation.clamp(0.0, MAX_SATURATION);
    }

    /// `FoodData.setExhaustion` (commandes, tests, NBT).
    pub fn set_exhaustion(&mut self, exhaustion: f32) {
        self.exhaustion_level = exhaustion.clamp(0.0, MAX_EXHAUSTION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La table d'aliments est exactement celle de `Foods.java` (l.7-46) :
    /// 40 entrées, valeurs nutrition/saturation au centième près.
    #[test]
    fn table_aliments_identique_a_foods_java() {
        assert_eq!(FOODS.len(), 40, "Foods.java : 40 FoodProperties");
        let attendus: &[(&str, i32, f32)] = &[
            ("apple", 4, 0.3),
            ("baked_potato", 5, 0.6),
            ("beef", 3, 0.3),
            ("beetroot", 1, 0.6),
            ("beetroot_soup", 6, 0.6),
            ("bread", 5, 0.6),
            ("carrot", 3, 0.6),
            ("chicken", 2, 0.3),
            ("chorus_fruit", 4, 0.3),
            ("cod", 2, 0.1),
            ("cooked_beef", 8, 0.8),
            ("cooked_chicken", 6, 0.6),
            ("cooked_cod", 5, 0.6),
            ("cooked_mutton", 6, 0.8),
            ("cooked_porkchop", 8, 0.8),
            ("cooked_rabbit", 5, 0.6),
            ("cooked_salmon", 6, 0.8),
            ("cookie", 2, 0.1),
            ("dried_kelp", 1, 0.3),
            ("enchanted_golden_apple", 4, 1.2),
            ("golden_apple", 4, 1.2),
            ("golden_carrot", 6, 1.2),
            ("honey_bottle", 6, 0.1),
            ("melon_slice", 2, 0.3),
            ("mushroom_stew", 6, 0.6),
            ("mutton", 2, 0.3),
            ("poisonous_potato", 2, 0.3),
            ("porkchop", 3, 0.3),
            ("potato", 1, 0.3),
            ("pufferfish", 1, 0.1),
            ("pumpkin_pie", 8, 0.3),
            ("rabbit", 3, 0.3),
            ("rabbit_stew", 10, 0.6),
            ("rotten_flesh", 4, 0.1),
            ("salmon", 2, 0.1),
            ("spider_eye", 2, 0.8),
            ("suspicious_stew", 6, 0.6),
            ("sweet_berries", 2, 0.1),
            ("glow_berries", 2, 0.1),
            ("tropical_fish", 1, 0.1),
        ];
        assert_eq!(attendus.len(), FOODS.len());
        for (name, nutrition, saturation) in attendus {
            let f = food_properties(name).unwrap_or_else(|| panic!("{name} manquant"));
            assert_eq!(f.nutrition, *nutrition, "{name} : nutrition");
            assert!(
                (f.saturation_modifier - saturation).abs() < 1e-6,
                "{name} : saturationModifier"
            );
        }
        // Flags spéciaux de `Foods.java`.
        assert!(food_properties("golden_apple").unwrap().can_always_eat);
        assert!(
            food_properties("enchanted_golden_apple")
                .unwrap()
                .can_always_eat
        );
        assert!(food_properties("chorus_fruit").unwrap().can_always_eat);
        assert!(food_properties("suspicious_stew").unwrap().can_always_eat);
        assert!(food_properties("dried_kelp").unwrap().fast_food);
        assert!(food_properties("cooked_beef").unwrap().is_meat);
        assert!(!food_properties("apple").unwrap().is_meat);
        // Le gâteau est un bloc (`CakeBlock`), pas un `FoodProperties`.
        assert!(food_properties("cake").is_none());
    }

    /// `FoodData.eat` : borné à 20, saturation ≤ faim.
    #[test]
    fn eat_borne_faim_et_saturation() {
        let mut f = FoodData::new();
        assert_eq!((f.food_level(), f.saturation_level()), (20, 5.0));
        // Rassasié : la saturation monte encore (bornée à la faim).
        f.eat(4, 0.3);
        assert_eq!(f.food_level(), 20);
        assert!((f.saturation_level() - 7.4).abs() < 1e-6, "5 + 4*0.3*2");
        // Faim basse : nutrition + saturation bornées à la faim résultante.
        f.set_food_level(4);
        f.set_saturation(3.0);
        f.eat(4, 0.3);
        assert_eq!(f.food_level(), 8);
        assert!((f.saturation_level() - 5.4).abs() < 1e-6, "3 + 2.4");
        // Plafond saturation : 1.2 (pomme dorée) borné à la faim.
        f.set_food_level(2);
        f.set_saturation(0.0);
        f.eat(4, 1.2);
        assert_eq!(f.food_level(), 6);
        assert!((f.saturation_level() - 6.0).abs() < 1e-6, "min(9.6, 6)");
    }

    /// Régénération rapide (`FoodData.tick` l.47-54) : faim 20, saturation > 0,
    /// 1 PV / 10 ticks, coût `min(saturation, 6)`.
    #[test]
    fn regeneration_rapide_saturee() {
        let mut f = FoodData::new();
        f.set_saturation(6.0);
        for _ in 0..HEALTH_TICK_COUNT_SATURATED - 1 {
            assert_eq!(
                f.tick(true, Difficulty::Normal, true, 10.0),
                FoodTickOutcome::None
            );
        }
        assert_eq!(
            f.tick(true, Difficulty::Normal, true, 10.0),
            FoodTickOutcome::Heal(1.0),
            "min(6,6)/6 = 1 PV au 10e tick"
        );
        assert!((f.exhaustion_level() - 6.0).abs() < 1e-6, "coût 6");
        // Saturation faible : soin proportionnel `min(sat, 6)/6`.
        let mut g = FoodData::new();
        g.set_saturation(3.0);
        for _ in 0..HEALTH_TICK_COUNT_SATURATED - 1 {
            g.tick(true, Difficulty::Normal, true, 10.0);
        }
        assert_eq!(
            g.tick(true, Difficulty::Normal, true, 10.0),
            FoodTickOutcome::Heal(0.5)
        );
    }

    /// Régénération lente (`FoodData.tick` l.55-61) : faim ≥ 18, 1 PV / 80
    /// ticks, coût 6 ; coupée par `naturalRegeneration=false`.
    #[test]
    fn regeneration_lente_et_gamerule() {
        let mut f = FoodData::new();
        f.set_food_level(18);
        f.set_saturation(0.0);
        for _ in 0..HEALTH_TICK_COUNT - 1 {
            assert_eq!(
                f.tick(true, Difficulty::Normal, true, 10.0),
                FoodTickOutcome::None
            );
        }
        assert_eq!(
            f.tick(true, Difficulty::Normal, true, 10.0),
            FoodTickOutcome::Heal(1.0)
        );
        assert!((f.exhaustion_level() - EXHAUSTION_HEAL).abs() < 1e-6);
        // Règle éteinte : aucune régénération, minuteur remis à zéro.
        let mut g = FoodData::new();
        g.set_food_level(18);
        g.set_saturation(0.0);
        for _ in 0..200 {
            assert_eq!(
                g.tick(true, Difficulty::Normal, false, 10.0),
                FoodTickOutcome::None
            );
        }
        assert!((g.exhaustion_level()).abs() < 1e-6, "aucun coût");
    }

    /// Famine (`FoodData.tick` l.62-70) : 1 dégât / 80 ticks, condition de
    /// PV/difficulté Vanilla.
    #[test]
    fn famine_selon_pv_et_difficulte() {
        let mut f = FoodData::new();
        f.set_food_level(0);
        f.set_saturation(0.0);
        for _ in 0..HEALTH_TICK_COUNT - 1 {
            assert_eq!(
                f.tick(false, Difficulty::Normal, true, 20.0),
                FoodTickOutcome::None
            );
        }
        assert_eq!(
            f.tick(false, Difficulty::Normal, true, 20.0),
            FoodTickOutcome::Starve,
            "PV > 10 : famine en Normal"
        );
        // PV = 1 en Normal : pas de famine ; en Hard : famine.
        let mut n = FoodData::new();
        n.set_food_level(0);
        n.set_saturation(0.0);
        for _ in 0..HEALTH_TICK_COUNT {
            assert_eq!(
                n.tick(false, Difficulty::Normal, true, 1.0),
                FoodTickOutcome::None
            );
        }
        let mut h = FoodData::new();
        h.set_food_level(0);
        h.set_saturation(0.0);
        for _ in 0..HEALTH_TICK_COUNT - 1 {
            h.tick(false, Difficulty::Hard, true, 1.0);
        }
        assert_eq!(
            h.tick(false, Difficulty::Hard, true, 1.0),
            FoodTickOutcome::Starve
        );
        // La famine ne dépend pas de `naturalRegeneration` (Vanilla).
        let mut p = FoodData::new();
        p.set_food_level(0);
        p.set_saturation(0.0);
        for _ in 0..HEALTH_TICK_COUNT - 1 {
            p.tick(false, Difficulty::Normal, false, 20.0);
        }
        assert_eq!(
            p.tick(false, Difficulty::Normal, false, 20.0),
            FoodTickOutcome::Starve
        );
    }

    /// Effet de l'exhaustion (`FoodData.tick` l.37-44) : > 4 → saturation -1,
    /// sinon faim -1 (jamais en Peaceful).
    #[test]
    fn exhaustion_au_dessus_de_4() {
        let mut f = FoodData::new();
        f.set_exhaustion(4.5);
        f.set_saturation(2.0);
        f.tick(false, Difficulty::Normal, true, 20.0);
        assert!((f.exhaustion_level() - 0.5).abs() < 1e-6);
        assert!((f.saturation_level() - 1.0).abs() < 1e-6);
        assert_eq!(f.food_level(), 20, "saturation absorbait la perte");

        let mut g = FoodData::new();
        g.set_exhaustion(4.5);
        g.set_saturation(0.0);
        g.tick(false, Difficulty::Normal, true, 20.0);
        assert_eq!(g.food_level(), 19);

        let mut p = FoodData::new();
        p.set_exhaustion(4.5);
        p.set_saturation(0.0);
        p.tick(false, Difficulty::Peaceful, true, 20.0);
        assert_eq!(p.food_level(), 20, "Peaceful : pas de perte de faim");
    }

    /// `addExhaustion` plafonne à 40 (`FoodData.java` l.107).
    #[test]
    fn exhaustion_plafonnee() {
        let mut f = FoodData::new();
        f.add_exhaustion(100.0);
        assert!((f.exhaustion_level() - MAX_EXHAUSTION).abs() < 1e-6);
    }

    /// Le minuteur de régén est remis à zéro hors condition (`else` l.71-73).
    #[test]
    fn minuteur_remis_a_zero_sans_condition() {
        let mut f = FoodData::new();
        f.set_food_level(10); // ni ≥ 18 ni ≤ 0 : aucune branche ne tick
        for _ in 0..5 {
            f.tick(false, Difficulty::Normal, true, 20.0);
        }
        assert_eq!(f.tick_timer, 0);
    }

    /// `Player.aiStep` (l.484-485) : +1 faim tous les 10 ticks (`tickCount %
    /// 10 == 0`) en Peaceful avec `naturalRegeneration`, tant que
    /// `needsFood()` — **sans** saturation (formule Java).
    #[test]
    fn faim_peaceful_un_point_tous_les_10_ticks() {
        let mut f = FoodData::new();
        f.set_food_level(4);
        f.set_saturation(0.0);
        let mut gains = Vec::new();
        for tick_count in 0..=30 {
            if f.tick_peaceful(Difficulty::Peaceful, true, tick_count) {
                gains.push(tick_count);
            }
        }
        assert_eq!(gains, vec![0, 10, 20, 30], "`tickCount % 10 == 0`");
        assert_eq!(f.food_level(), 8, "4 × +1");
        assert!(
            f.saturation_level().abs() < 1e-6,
            "Java : `setFoodLevel` sans saturation"
        );

        // Faim pleine : `needsFood()` faux, jamais au-delà de 20.
        let mut full = FoodData::new();
        for tick_count in 0..=100 {
            assert!(!full.tick_peaceful(Difficulty::Peaceful, true, tick_count));
        }
        assert_eq!(full.food_level(), 20);

        // Hors Peaceful, ou `naturalRegeneration=false` : aucune montée.
        let mut other = FoodData::new();
        other.set_food_level(4);
        for tick_count in 0..=30 {
            assert!(!other.tick_peaceful(Difficulty::Hard, true, tick_count));
            assert!(!other.tick_peaceful(Difficulty::Peaceful, false, tick_count));
            assert!(!other.tick_peaceful(Difficulty::Easy, true, tick_count));
        }
        assert_eq!(other.food_level(), 4);
    }

    /// `Player.aiStep` Peaceful puis `FoodData.tick` (ordre de `Player.tick`) :
    /// la montée de faim du tick est visible par le tick de faim **du même
    /// tick** — l'épuisement qui tombe sur un point rendu ne l'efface pas.
    #[test]
    fn peaceful_avant_food_tick_meme_tick() {
        let mut f = FoodData::new();
        f.set_food_level(0);
        f.set_saturation(0.0);
        f.set_exhaustion(4.5);
        // Ordre `Player.tick` : `aiStep` (+1 faim : 0 → 1) **avant**
        // `FoodData.tick` (l'exhaustion > 4 retombe, mais la perte de faim est
        // bloquée en Peaceful) → la faim finit à 1.
        assert!(f.tick_peaceful(Difficulty::Peaceful, true, 10));
        let out = f.tick(false, Difficulty::Peaceful, true, 20.0);
        assert_eq!(out, FoodTickOutcome::None);
        assert_eq!(f.food_level(), 1, "Peaceful : la perte d'exhaustion ne faime pas");
    }

    /// Une pile d'item pur se résout par son nom ; une pile de **bloc** avec
    /// le même id numérique n'est jamais mangeable (`ItemStack.isEdible`).
    #[test]
    fn resolution_par_pile_item_vs_bloc() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let apple = crate::minecraft_data::item_id_by_name("apple").unwrap() as u16;
        let pure = crate::inventory::ItemStack::new_item(apple, 1);
        let block = crate::inventory::ItemStack::new(apple, 1);
        assert_eq!(
            food_properties_for_stack(&pure).unwrap().nutrition,
            4,
            "pomme : 4/0.3 (Foods.java l.7)"
        );
        assert!(food_properties_for_stack(&block).is_none());
        let stone = crate::inventory::ItemStack::new(crate::world::chunk::BLOCK_STONE, 1);
        assert!(food_properties_for_stack(&stone).is_none());
    }
}
