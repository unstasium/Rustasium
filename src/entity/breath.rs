// entity/breath.rs — Air/bulles du joueur (apnée, noyade, HUD) : port de
// `Entity.getAirSupply`/`setAirSupply` (`Entity.java` l.2222-2232),
// `LivingEntity.decreaseAirSupply`/`increaseAirSupply` (l.555-562) et de la
// boucle d'apnée de `LivingEntity.baseTick` (l.354-378).
//
// Vanilla (1.20.1) :
//   · `DATA_AIR_SUPPLY_ID` démarre à `getMaxAirSupply()` = 300 ;
//   · les **yeux** dans l'eau (`isEyeInFluid(FluidTags.WATER)`, hors
//     `bubble_column`) font baisser l'air de 1/tick
//     (`decreaseAirSupply`) ;
//   · **Respiration** (enchantement du casque, `respiration_level` dans
//     `app::gameplay`) : `LivingEntity.decreaseAirSupply` ne baisse l'air que
//     sur un tirage `1/(niveau + 1)` (`respiration_air_keep_chance` dans
//     `entity::enchant_effects`) — branché dans
//     `App::update_environment` ;
//   · **Water Breathing** / **Conduit Power** (`MobEffectUtil.hasWaterBreathing` :
//     `can_breathe_underwater` / `has_water_breathing`) : `flag1` faux, l'air
//     est maintenu plein — branché dans `App::update_environment` ;
//   · à `-20` l'air retombe à 0 et le joueur prend `drown` **2,0** dégâts
//     (cadence : un dégât toutes les 20 baisses, soit à 320, 340… ticks) ;
//   · sinon, l'air remonte de +4/tick borné à 300 (`increaseAirSupply`).
//
// Écart documenté : `LivingEntity.tryAddFrost` (modificateur de vitesse
// `−0,05 × percentFrozen` ajouté à `MOVEMENT_SPEED` dans `aiStep`) n'est pas
// lu par la physique. `canBreatheUnderwater` (MobType.UNDEAD) est faux pour le
// joueur.
//
// HUD : `Gui.renderPlayerHealth` (branche « air », Gui.java l.800-818) dessine
// jusqu'à 10 bulles depuis le bord droit de la barre :
//   `k6 = ceil((air - 2) * 10 / 300)` bulles pleines (16,18 d'`icons.png`),
//   `l6 = ceil(air * 10 / 300) - k6` bulles « qui éclatent » (25,18),
//   le tout dessiné de droite (`j1 - j5*8 - 9`) à gauche.

/// Air maximal (`Entity.getMaxAirSupply` = 300).
pub const MAX_AIR_SUPPLY: i32 = 300;
/// Baisse d'air par tick sous l'eau (`LivingEntity.decreaseAirSupply` : -1 ;
/// la Respiration n'est pas portée).
pub const AIR_DECREASE: i32 = 1;
/// Remontée d'air par tick hors de l'eau (`LivingEntity.increaseAirSupply` :
/// +4, borné à `MAX_AIR_SUPPLY`).
pub const AIR_INCREASE: i32 = 4;
/// Seuil de noyade (`LivingEntity.baseTick` : `getAirSupply() == -20`).
pub const DROWN_THRESHOLD: i32 = -20;
/// Dégâts de noyade (`hurt(damageSources().drown(), 2.0F)`).
pub const DROWN_DAMAGE: f32 = 2.0;
/// `Entity.getTicksRequiredToFreeze()` (l.2251) : 140 ticks pour être gelé.
pub const TICKS_REQUIRED_TO_FREEZE: i32 = 140;
/// `LivingEntity.aiStep` : +1 tick de gel par tick dans la poudreuse.
pub const FREEZE_INCREASE: i32 = 1;
/// `LivingEntity.aiStep` : −2 ticks de gel par tick hors poudreuse.
pub const FREEZE_DECREASE: i32 = 2;
/// Cadence des dégâts de gel (`LivingEntity.aiStep` : `tickCount % 40 == 0`).
pub const FREEZE_DAMAGE_INTERVAL: u64 = 40;
/// Dégâts appliqués quand le joueur est entièrement gelé (`hurt(freeze, 1.0)`).
pub const FREEZE_DAMAGE: f32 = 1.0;

/// État d'une bulle du HUD (port de la branche « air » de
/// `Gui.renderPlayerHealth`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleState {
    /// Rien (position non dessinée).
    Empty,
    /// Bulle pleine — `blit(16, 18)`.
    Full,
    /// Bulle « qui éclate » — `blit(25, 18)`.
    Popping,
}

/// Air du joueur + drapeau « yeux dans l'eau » du dernier tick (pour le HUD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breath {
    air: i32,
    /// `Entity.fluidOnEyes` contient WATER au dernier tick (`isEyeInFluid`) —
    /// mis à jour par `app::gameplay::update_environment`, lu par le HUD.
    eye_in_water: bool,
    /// `Entity.getTicksFrozen()` (`DATA_TICKS_FROZEN`) : 0..140, avancé par
    /// `LivingEntity.aiStep` selon `isInPowderSnow`/`canFreeze` et remis à 0
    /// par le feu (`Entity.baseTick`). Lu par l'overlay poudreuse
    /// (`Gui.render` : `getPercentFrozen`).
    ticks_frozen: i32,
    /// `Entity.tickCount` : compteur de ticks du joueur, pour la cadence des
    /// dégâts de gel (`LivingEntity.aiStep` : `tickCount % 40 == 0`).
    tick_count: u64,
}

impl Default for Breath {
    fn default() -> Self {
        Self::new()
    }
}

impl Breath {
    /// Air plein (300) — `DATA_AIR_SUPPLY_ID` initialisé à `getMaxAirSupply`.
    pub fn new() -> Self {
        Self {
            air: MAX_AIR_SUPPLY,
            eye_in_water: false,
            ticks_frozen: 0,
            tick_count: 0,
        }
    }

    /// Air courant (`getAirSupply`).
    pub fn air(&self) -> i32 {
        self.air
    }

    /// Fixe l'air (`setAirSupply`).
    pub fn set_air(&mut self, air: i32) {
        self.air = air;
    }

    /// `getMaxAirSupply` = 300.
    pub fn max(&self) -> i32 {
        MAX_AIR_SUPPLY
    }

    /// Les yeux étaient-ils dans l'eau au dernier tick (`isEyeInFluid(WATER)`) ?
    pub fn eye_in_water(&self) -> bool {
        self.eye_in_water
    }

    /// `Entity.getTicksFrozen()` (`DATA_TICKS_FROZEN`).
    pub fn ticks_frozen(&self) -> i32 {
        self.ticks_frozen
    }

    /// `Entity.setTicksFrozen` : stocke la valeur (jamais négative).
    pub fn set_ticks_frozen(&mut self, ticks: i32) {
        self.ticks_frozen = ticks.max(0);
    }

    /// `Entity.getPercentFrozen()` (l.2242) :
    /// `(float)min(getTicksFrozen(), getTicksRequiredToFreeze()) / 140`.
    pub fn percent_frozen(&self) -> f32 {
        self.ticks_frozen.min(TICKS_REQUIRED_TO_FREEZE) as f32
            / TICKS_REQUIRED_TO_FREEZE as f32
    }

    /// `LivingEntity.aiStep` (l.2555-2561) : +1 (borné à 140) dans la
    /// poudreuse quand `canFreeze`, sinon −2 (borné à 0). Incrémente aussi le
    /// compteur de ticks (`Entity.tickCount`).
    pub fn tick_freezing(&mut self, in_powder_snow: bool, can_freeze: bool) {
        self.tick_count = self.tick_count.wrapping_add(1);
        if in_powder_snow && can_freeze {
            self.ticks_frozen = (self.ticks_frozen + FREEZE_INCREASE).min(TICKS_REQUIRED_TO_FREEZE);
        } else {
            self.ticks_frozen = (self.ticks_frozen - FREEZE_DECREASE).max(0);
        }
    }

    /// `LivingEntity.isFullyFrozen()`.
    pub fn is_fully_frozen(&self) -> bool {
        self.ticks_frozen >= TICKS_REQUIRED_TO_FREEZE
    }

    /// Dégâts de gel dus ce tick (`LivingEntity.aiStep` :
    /// `tickCount % 40 == 0 && isFullyFrozen() && canFreeze()`).
    pub fn freeze_damage_due(&self) -> bool {
        self.tick_count % FREEZE_DAMAGE_INTERVAL == 0 && self.is_fully_frozen()
    }

    /// Compteur de ticks du joueur (`Entity.tickCount`).
    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    /// Restaure le compteur de ticks (`player.json`, `Entity.tickCount`).
    pub fn set_tick_count(&mut self, tick_count: u64) {
        self.tick_count = tick_count;
    }

    /// Respawn : air plein, aucun drapeau.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// `LivingEntity.increaseAirSupply` : +4 borné à 300.
    pub fn increase(&mut self) {
        self.air = (self.air + AIR_INCREASE).min(MAX_AIR_SUPPLY);
    }

    /// `LivingEntity.decreaseAirSupply` : -1 (la chance d'ignorer la baisse
    /// via **Respiration** est tirée par l'appelant,
    /// `enchant_effects::respiration_air_keep_chance`, dans
    /// `App::update_environment`).
    pub fn decrease(&mut self) {
        self.air -= AIR_DECREASE;
    }

    /// Un tick d'apnée (`LivingEntity.baseTick` l.354-378).
    ///
    /// - `eye_in_water` : `isEyeInFluid(WATER)` et le bloc des yeux n'est pas
    ///   une colonne de bulles ;
    /// - `can_decrease` : `flag1` Vanilla — faux pour le créatif/spectateur
    ///   (`abilities.invulnerable`) et pour Water Breathing/Conduit Power
    ///   (`has_water_breathing`, appliqué par `App::update_environment`).
    ///
    /// Retourne `true` quand la noyade frappe (`air == -20` → 0, 2 dégâts).
    pub fn tick(&mut self, eye_in_water: bool, can_decrease: bool) -> bool {
        self.eye_in_water = eye_in_water;
        if eye_in_water {
            if can_decrease {
                self.decrease();
                if self.air == DROWN_THRESHOLD {
                    self.air = 0;
                    return true;
                }
            }
        } else if self.air < MAX_AIR_SUPPLY {
            self.increase();
        }
        false
    }

    /// La ligne de bulles est-elle dessinée ? (`Gui.renderPlayerHealth` :
    /// `isEyeInFluid(WATER) || air < max`).
    pub fn show_hud(&self) -> bool {
        self.eye_in_water || self.air < MAX_AIR_SUPPLY
    }

    /// Les 10 bulles du HUD, **de gauche à droite** (index 0 = `x = bar_x`) —
    /// port exact de `Gui.renderPlayerHealth` : `k6` bulles pleines aux
    /// positions les plus à droite, puis `l6` bulles « qui éclatent ».
    pub fn hud_bubbles(&self) -> [BubbleState; 10] {
        let max = MAX_AIR_SUPPLY as f64;
        let air = self.air.min(MAX_AIR_SUPPLY);
        // `Mth.ceil((air - 2) * 10 / max)` / `Mth.ceil(air * 10 / max) - k6`.
        let k6 = (((air - 2) as f64) * 10.0 / max).ceil() as i32;
        let l6 = ((air as f64) * 10.0 / max).ceil() as i32 - k6;
        let mut out = [BubbleState::Empty; 10];
        // Vanilla dessine `j5 = 0..k6+l6` depuis la droite (`j1 - j5*8 - 9`).
        let count = (k6 + l6).clamp(0, 10);
        for j5 in 0..count {
            let idx = 9 - j5 as usize;
            out[idx] = if j5 < k6 {
                BubbleState::Full
            } else {
                BubbleState::Popping
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Air plein par défaut (300), remontée +4 bornée à 300, baisse -1.
    #[test]
    fn air_supply_vanilla() {
        let mut b = Breath::new();
        assert_eq!(b.air(), MAX_AIR_SUPPLY);
        b.set_air(0);
        b.increase();
        assert_eq!(b.air(), AIR_INCREASE);
        b.set_air(298);
        b.increase();
        assert_eq!(b.air(), MAX_AIR_SUPPLY, "borné à 300");
        b.decrease();
        assert_eq!(b.air(), MAX_AIR_SUPPLY - 1);
    }

    /// Sous l'eau : -1/tick ; la noyade frappe à `air == -20` (320e tick) puis
    /// toutes les 20 baisses (cadence `drown` 2,0 / 20 ticks).
    #[test]
    fn noyade_a_320_ticks_puis_toutes_les_20_baisses() {
        let mut b = Breath::new();
        let mut hits = Vec::new();
        for tick in 1..=400 {
            if b.tick(true, true) {
                hits.push(tick);
            }
        }
        assert_eq!(hits, vec![320, 340, 360, 380, 400], "cadence de noyade");
        assert_eq!(b.air(), 0, "l'air retombe à 0 après chaque noyade");
    }

    /// Hors de l'eau : +4/tick jusqu'à 300 ; les yeux dans l'eau sans droit de
    /// baisse (créatif) ne font ni baisser ni remonter l'air.
    #[test]
    fn remontee_hors_de_leau_et_invulnerable() {
        let mut b = Breath::new();
        b.set_air(0);
        for _ in 0..100 {
            assert!(!b.tick(false, true));
        }
        assert_eq!(b.air(), MAX_AIR_SUPPLY, "100 ticks × 4 > 300");

        // Créatif (`can_decrease = false`) sous l'eau : l'air ne bouge pas.
        let mut c = Breath::new();
        c.set_air(100);
        for _ in 0..50 {
            assert!(!c.tick(true, false));
        }
        assert_eq!(c.air(), 100);
        assert!(c.eye_in_water());
        assert!(c.show_hud(), "yeux dans l'eau → bulles visibles");
    }

    /// HUD : 300 → 10 bulles pleines ; à 271 la bulle la plus à **gauche**
    /// éclate (`l6 = 1`) ; à 0 aucune bulle ; tout reste borné à 10.
    #[test]
    fn bulles_hud_bornees_et_formule_vanilla() {
        let mut b = Breath::new();
        assert_eq!(b.hud_bubbles(), [BubbleState::Full; 10]);
        assert!(!b.show_hud(), "air plein et hors de l'eau : rien");

        b.set_air(271);
        let icons = b.hud_bubbles();
        assert_eq!(icons[0], BubbleState::Popping, "bulle gauche en transition");
        assert!(icons[1..].iter().all(|s| *s == BubbleState::Full));
        assert!(b.show_hud());

        b.set_air(270);
        let icons = b.hud_bubbles();
        assert_eq!(icons[0], BubbleState::Empty, "9 bulles pleines");
        assert!(icons[1..].iter().all(|s| *s == BubbleState::Full));

        b.set_air(0);
        assert_eq!(b.hud_bubbles(), [BubbleState::Empty; 10]);

        // Air hors bornes (négatif pendant la noyade) : aucune panique.
        b.set_air(-19);
        assert_eq!(b.hud_bubbles(), [BubbleState::Empty; 10]);
        b.set_air(400);
        assert_eq!(b.hud_bubbles(), [BubbleState::Full; 10]);
    }

    /// `LivingEntity.aiStep` : +1/tick dans la poudreuse (borné à 140),
    /// −2/tick sinon (borné à 0) ; `getPercentFrozen = min(ticks, 140)/140`.
    #[test]
    fn gel_poudreuse_vanilla() {
        let mut b = Breath::new();
        assert_eq!(b.ticks_frozen(), 0);
        assert_eq!(b.percent_frozen(), 0.0);

        b.tick_freezing(true, true);
        assert_eq!(b.ticks_frozen(), 1);
        for _ in 0..200 {
            b.tick_freezing(true, true);
        }
        assert_eq!(b.ticks_frozen(), TICKS_REQUIRED_TO_FREEZE);
        assert_eq!(b.percent_frozen(), 1.0);

        b.tick_freezing(false, true);
        assert_eq!(b.ticks_frozen(), 138);
        b.tick_freezing(true, false);
        assert_eq!(b.ticks_frozen(), 136, "incapable de geler → dégel");
        for _ in 0..100 {
            b.tick_freezing(false, false);
        }
        assert_eq!(b.ticks_frozen(), 0, "borné à 0");

        b.set_ticks_frozen(70);
        assert!((b.percent_frozen() - 0.5).abs() < 1e-7);
        b.set_ticks_frozen(-3);
        assert_eq!(b.ticks_frozen(), 0);
    }

    /// `LivingEntity.aiStep` : dégâts de gel seulement quand `isFullyFrozen()`
    /// et `tickCount % 40 == 0`.
    #[test]
    fn degats_de_gel_toutes_les_40_ticks() {
        let mut b = Breath::new();
        assert!(!b.freeze_damage_due());
        b.set_ticks_frozen(TICKS_REQUIRED_TO_FREEZE);
        assert!(b.is_fully_frozen());
        for _ in 0..(FREEZE_DAMAGE_INTERVAL - 1) {
            b.tick_freezing(true, true);
            assert!(!b.freeze_damage_due(), "pas de dégâts avant 40 ticks");
        }
        b.tick_freezing(true, true);
        assert_eq!(b.tick_count(), FREEZE_DAMAGE_INTERVAL);
        assert!(b.freeze_damage_due(), "40e tick : 1,0 dégât de gel");

        // Pas entièrement gelé : aucun dégât même à un multiple de 40.
        let mut not_full = Breath::new();
        for _ in 0..FREEZE_DAMAGE_INTERVAL {
            not_full.tick_freezing(true, true);
        }
        assert_eq!(not_full.tick_count(), FREEZE_DAMAGE_INTERVAL);
        assert_eq!(not_full.ticks_frozen(), 40);
        assert!(!not_full.freeze_damage_due(), "pas entièrement gelé");
    }
}
