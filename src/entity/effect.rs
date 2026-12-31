// entity/effect.rs — Effets de statut actifs (potion, beacon, …).
//
// Modèle pur, prêt à être câblé dans `App`/le HUD : aucun rendu ; seule la
// traduction des identifiants numériques d'effets (1..33) passe par
// `minecraft_data`. Il reprend les champs utiles de
// `net.minecraft.world.effect.MobEffectInstance` (1.20.1) :
//   - `amplifier` (0 = niveau I, 1 = niveau II, …) ;
//   - `duration` en ticks, `-1` = infini (`isInfiniteDuration`) ;
//   - `ambient`, `visible` (particules) et `showIcon` pour l'affichage.
//
// `ActiveEffects::add` applique `MobEffectInstance.update` (l.80-124) avec la
// chaîne `hiddenEffect` complète :
//   - un amplificateur supérieur remplace l'instance visible, et si la nouvelle
//     durée est plus courte (`isShorterDurationThan`), l'ancienne devient
//     `hiddenEffect` (en conservant la chaîne cachée existante derrière elle) ;
//   - un effet plus faible mais plus long est chaîné dans `hiddenEffect` ;
//   - à l'expiration de l'effet visible (`tick`, l.166-185), `setDetailsFrom`
//     copie les détails du premier effet caché, qui prend le relais ; les
//     durées de toute la chaîne décrémentent ensemble (`tickDownDuration`,
//     récursif sur `hiddenEffect`).
//
// `ActiveEffects::tick` correspond à `MobEffectInstance.tick`
// (`tickDownDuration` : `duration - 1`, jamais pour `-1`) et à
// `LivingEntity.tickEffects` qui retire l'instance dès qu'elle n'a plus de
// durée (`duration == 0` et pas d'effet caché infini/positif).
//
// La sérialisation NBT des effets (`to_nbt`/`from_nbt`) suit
// `MobEffectInstance.save` / `writeDetailsTo` / `loadSpecifiedEffect`
// (l.253-312) : `Id` Int, `Amplifier` Byte, `Duration` Int, `Ambient`/
// `ShowParticles`/`ShowIcon` Byte, `HiddenEffect` Compound récursif et
// `FactorCalculationData` pour Darkness.
//
// Écarts documentés :
//   - `MobEffectInstance.tick` déclenche `MobEffect.applyEffectTick` et le
//     callback `onEffectUpdated` ; ces hooks vivent hors de ce modèle pur.

use mc_anvil::nbt::Tag;

/// Identifiant de registre de l'effet Darkness (1.20.1, `MobEffects.DARKNESS`).
pub const DARKNESS_EFFECT_ID: &str = "minecraft:darkness";
/// `MobEffects.DARKNESS_EFFECT_FACTOR_PADDING_DURATION_TICKS` = 22.
/// Durée de la rampe d'entrée/sortie du facteur (`MobEffectInstance.FactorData`).
pub const DARKNESS_EFFECT_FACTOR_PADDING_DURATION_TICKS: i32 = 22;
/// `Warden.applyDarknessAround(..., 260, ..., false, false)` : durée 260 ticks.
pub const DARKNESS_EFFECT_DURATION: i32 = 260;
/// `MobEffectUtil.addEffectToPlayersAround(..., 200)` : rafraîchissement quand
/// l'instance restante est `endsWithin(200 - 1)`.
pub const DARKNESS_EFFECT_REFRESH_THRESHOLD: i32 = 200;
/// `Warden.applyDarknessAround(serverlevel, position, this, 20)`.
pub const WARDEN_DARKNESS_RADIUS: f32 = 20.0;
/// `Warden.applyDarknessAround` toutes les 120 ticks
/// (`(tickCount + getId()) % 120 == 0`).
pub const WARDEN_DARKNESS_INTERVAL: i32 = 120;
/// `Warden.applyDarknessAround(serverlevel, ..., 40)` du hurleur sculk
/// (`SculkShriekerBlockEntity.DARKNESS_RADIUS`).
pub const SCULK_SHRIEKER_DARKNESS_RADIUS: f32 = 40.0;

/// `MobEffectInstance.FactorData` (1.20.1) : rampe du facteur d'un effet
/// (Darkness) entre `factor_start` et `factor_target` sur `padding_duration`
/// ticks, avec interpolation au tick de rendu (`getFactor`).
///
/// Vanilla ne crée ces données que pour les effets dont
/// `MobEffect.createFactorData()` n'est pas vide ; seul Darkness en a un en
/// 1.20.1 (`new FactorData(22)`).
#[derive(Clone, Debug, PartialEq)]
pub struct FactorData {
    /// `padding_duration` (22 pour Darkness).
    padding_duration: i32,
    factor_start: f32,
    factor_target: f32,
    factor_current: f32,
    ticks_active: i32,
    factor_previous_frame: f32,
    had_effect_last_tick: bool,
}

impl FactorData {
    /// `new FactorData(int paddingDuration)` : `(padding, 0, 1, 0, 0, 0, false)`.
    pub fn new(padding_duration: i32) -> Self {
        Self {
            padding_duration,
            factor_start: 0.0,
            factor_target: 1.0,
            factor_current: 0.0,
            ticks_active: 0,
            factor_previous_frame: 0.0,
            had_effect_last_tick: false,
        }
    }

    /// `FactorData.tick(MobEffectInstance)`.
    ///
    /// `flag = !instance.endsWithin(paddingDuration)` : l'effet est « actif »
    /// tant qu'il reste plus de `padding` ticks (ou s'il est infini).
    pub fn tick(&mut self, duration: i32, infinite: bool) {
        self.factor_previous_frame = self.factor_current;
        let flag = infinite || duration > self.padding_duration;
        self.ticks_active += 1;
        if self.had_effect_last_tick != flag {
            self.had_effect_last_tick = flag;
            self.ticks_active = 0;
            self.factor_start = self.factor_current;
            self.factor_target = if flag { 1.0 } else { 0.0 };
        }

        let f = (self.ticks_active as f32 / self.padding_duration.max(1) as f32).clamp(0.0, 1.0);
        self.factor_current = self.factor_start + (self.factor_target - self.factor_start) * f;
    }

    /// `FactorData.getFactor(LivingEntity, partialTick)` :
    /// `Mth.lerp(partialTick, factorPreviousFrame, factorCurrent)`.
    pub fn get_factor(&self, partial: f32) -> f32 {
        self.factor_previous_frame
            + (self.factor_current - self.factor_previous_frame) * partial
    }

    /// Valeur courante (diagnostic/tests).
    pub fn factor_current(&self) -> f32 {
        self.factor_current
    }
}

/// Un effet de statut appliqué à une entité.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveEffect {
    /// Identifiant de registre Vanilla, ex. `"minecraft:speed"`.
    pub id: String,
    /// Amplificateur : 0 = niveau I, 1 = niveau II, …
    pub amplifier: i32,
    /// Durée restante en ticks ; `-1` = infinie.
    pub duration: i32,
    /// Effet « ambiant » (beacon/conduit) : particules plus discrètes.
    pub ambient: bool,
    /// Afficher les particules (`MobEffectInstance.visible`).
    pub show_particles: bool,
    /// Afficher l'icône dans le HUD (`MobEffectInstance.showIcon`).
    pub show_icon: bool,
}

impl ActiveEffect {
    /// `MobEffectInstance.isInfiniteDuration` : durée `-1`.
    pub fn is_infinite(&self) -> bool {
        self.duration == -1
    }

    /// `MobEffectInstance.endsWithin(int)` : `!infinite && duration <= ticks`.
    pub fn ends_within(&self, ticks: i32) -> bool {
        !self.is_infinite() && self.duration <= ticks
    }

    /// `MobEffectInstance.hasRemainingDuration` (l.187-189).
    fn has_remaining_duration(&self) -> bool {
        self.is_infinite() || self.duration > 0
    }

    /// `MobEffectInstance.isShorterDurationThan` (l.126-128) :
    /// `!this.isInfiniteDuration() && (this.duration < other.duration ||
    /// other.isInfiniteDuration())`.
    fn is_shorter_duration_than(&self, other: &ActiveEffect) -> bool {
        !self.is_infinite() && (self.duration < other.duration || other.is_infinite())
    }

    /// `MobEffectInstance.setDetailsFrom` (l.72-78) : `duration`, `amplifier`,
    /// `ambient`, `visible` et `showIcon` (pas `hiddenEffect`, pas `factorData`).
    fn set_details_from(&mut self, other: &ActiveEffect) {
        self.duration = other.duration;
        self.amplifier = other.amplifier;
        self.ambient = other.ambient;
        self.show_particles = other.show_particles;
        self.show_icon = other.show_icon;
    }
}

/// Une instance d'effet et sa chaîne `hiddenEffect` (`MobEffectInstance`).
///
/// `head` est l'instance visible (celle exposée par `ActiveEffects::get`) ;
/// `hidden` est la liste chaînée des effets de secours qui prendront le relais
/// à l'expiration, dans l'ordre (`hiddenEffect.hiddenEffect`…).
#[derive(Clone, Debug, PartialEq)]
struct EffectChain {
    head: ActiveEffect,
    /// `MobEffectInstance.factorData` de CE maillon (`Some` pour Darkness) :
    /// chaque maillon `hiddenEffect` porte sa propre rampe, sérialisée et
    /// promue avec lui au relais.
    factor: Option<FactorData>,
    hidden: Option<Box<EffectChain>>,
}

/// `MobEffect.createFactorData()` : seul Darkness en crée un en 1.20.1.
fn default_factor(effect_id: &str) -> Option<FactorData> {
    if effect_id == DARKNESS_EFFECT_ID {
        Some(FactorData::new(DARKNESS_EFFECT_FACTOR_PADDING_DURATION_TICKS))
    } else {
        None
    }
}

impl EffectChain {
    fn single(head: ActiveEffect, factor: Option<FactorData>) -> Self {
        Self {
            head,
            factor,
            hidden: None,
        }
    }

    /// `MobEffectInstance.update` (l.80-124) : fusionne `other` dans cette
    /// instance (même effet), en créant/mettant à jour la chaîne cachée.
    /// Retourne `flag` (l'instance a changé).
    fn update(&mut self, other: &ActiveEffect) -> bool {
        let mut flag = false;
        if other.amplifier > self.head.amplifier {
            if other.is_shorter_duration_than(&self.head) {
                // `MobEffectInstance hidden = this.hiddenEffect;
                //  this.hiddenEffect = new MobEffectInstance(this);
                //  this.hiddenEffect.hiddenEffect = hidden;`
                // Le constructeur de copie ne recopie pas `hiddenEffect` et
                // recrée un `FactorData` ; on garde la chaîne existante
                // derrière la copie des détails de l'instance visible.
                let old_hidden = self.hidden.take();
                self.hidden = Some(Box::new(EffectChain {
                    head: self.head.clone(),
                    // `new MobEffectInstance(this)` recrée un `FactorData` neuf.
                    factor: default_factor(&self.head.id),
                    hidden: old_hidden,
                }));
            }
            self.head.amplifier = other.amplifier;
            self.head.duration = other.duration;
            flag = true;
        } else if self.head.is_shorter_duration_than(other) {
            if other.amplifier == self.head.amplifier {
                self.head.duration = other.duration;
                flag = true;
            } else if self.hidden.is_none() {
                self.hidden = Some(Box::new(EffectChain::single(
                    other.clone(),
                    default_factor(&self.head.id),
                )));
            } else if let Some(hidden) = self.hidden.as_mut() {
                // La valeur de retour de `hiddenEffect.update(other)` est
                // ignorée par Vanilla (l.104).
                hidden.update(other);
            }
        }

        // `if (!other.ambient && this.ambient || flag) this.ambient = other.ambient;`
        if (!other.ambient && self.head.ambient) || flag {
            self.head.ambient = other.ambient;
            flag = true;
        }
        if other.show_particles != self.head.show_particles {
            self.head.show_particles = other.show_particles;
            flag = true;
        }
        if other.show_icon != self.head.show_icon {
            self.head.show_icon = other.show_icon;
            flag = true;
        }
        flag
    }

    /// `MobEffectInstance.tick` (l.166-185), hors hooks `applyEffectTick`,
    /// `onEffectUpdated` et `factorData` (traité par `ActiveEffects::tick`) :
    /// décrémente toute la chaîne, puis bascule sur `hiddenEffect` si la durée
    /// visible atteint 0.
    fn tick(&mut self) {
        if self.head.has_remaining_duration() {
            self.tick_down_duration();
            if self.head.duration == 0 {
                if let Some(hidden) = self.hidden.take() {
                    let hidden = *hidden;
                    self.head.set_details_from(&hidden.head);
                    // Le `FactorData` du maillon promu prend le relais avec lui.
                    self.factor = hidden.factor;
                    self.hidden = hidden.hidden;
                }
            }
        }
        // `MobEffectInstance.tick` : `factorData.ifPresent(tick)` après la
        // décrémentation et un éventuel relais (même au dernier tick).
        if let Some(factor) = self.factor.as_mut() {
            factor.tick(self.head.duration, self.head.is_infinite());
        }
    }

    /// `MobEffectInstance.tickDownDuration` (l.191-199) : décrémente d'abord
    /// la chaîne cachée (récursif), puis l'instance courante via `mapDuration`
    /// (jamais `-1` ni `0`).
    fn tick_down_duration(&mut self) {
        if let Some(hidden) = self.hidden.as_mut() {
            hidden.tick_down_duration();
        }
        let duration = self.head.duration;
        if !self.head.is_infinite() && duration != 0 {
            self.head.duration = duration.wrapping_sub(1);
        }
    }

    /// Profondeur de la chaîne cachée (0 = pas de `hiddenEffect`).
    fn hidden_len(&self) -> usize {
        self.hidden.as_ref().map_or(0, |h| 1 + h.hidden_len())
    }

    /// `MobEffectInstance.save` / `writeDetailsTo` (l.253-276) récursif.
    /// Retourne `None` si l'identifiant d'effet n'est pas dans le registre
    /// Vanilla 1..33 (`MobEffect.getId` n'a pas d'équivalent pour une chaîne
    /// inconnue dans notre modèle ; elle serait écrite `Id: 0` et relue nulle).
    fn to_nbt(&self) -> Option<Tag> {
        let id = crate::minecraft_data::mob_effect_id(&self.head.id)?;
        let mut c = Tag::Compound(Vec::new());
        c.set("Id", Tag::Int(id));
        c.set(
            "Amplifier",
            Tag::Byte(self.head.amplifier as i8),
        );
        c.set("Duration", Tag::Int(self.head.duration));
        c.set("Ambient", Tag::Byte(self.head.ambient as i8));
        c.set("ShowParticles", Tag::Byte(self.head.show_particles as i8));
        c.set("ShowIcon", Tag::Byte(self.head.show_icon as i8));
        if let Some(hidden) = &self.hidden {
            if let Some(hidden_tag) = hidden.to_nbt() {
                c.set("HiddenEffect", hidden_tag);
            }
        }
        if let Some(factor) = &self.factor {
            c.set("FactorCalculationData", factor.to_nbt());
        }
        Some(c)
    }
}

/// ID d'un tag numérique NBT (`CompoundTag.getInt`/`getByte` tolérants).
fn nbt_i32(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

fn nbt_f32(tag: &Tag) -> Option<f32> {
    match tag {
        Tag::Byte(v) => Some(f32::from(*v)),
        Tag::Short(v) => Some(f32::from(*v)),
        Tag::Int(v) => Some(*v as f32),
        Tag::Long(v) => Some(*v as f32),
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        _ => None,
    }
}

/// `CompoundTag.getBoolean` : tout tag numérique non nul vaut vrai.
fn nbt_bool(tag: &Tag) -> Option<bool> {
    match tag {
        Tag::Byte(v) => Some(*v != 0),
        Tag::Short(v) => Some(*v != 0),
        Tag::Int(v) => Some(*v != 0),
        Tag::Long(v) => Some(*v != 0),
        _ => None,
    }
}

impl FactorData {
    /// `MobEffectInstance.FactorData.CODEC` (l.320-336) : champs `padding_duration`,
    /// `factor_start`, `factor_target`, `factor_current`, `ticks_active`,
    /// `factor_previous_frame`, `had_effect_last_tick`.
    fn to_nbt(&self) -> Tag {
        let mut c = Tag::Compound(Vec::new());
        c.set("padding_duration", Tag::Int(self.padding_duration));
        c.set("factor_start", Tag::Float(self.factor_start));
        c.set("factor_target", Tag::Float(self.factor_target));
        c.set("factor_current", Tag::Float(self.factor_current));
        c.set("ticks_active", Tag::Int(self.ticks_active));
        c.set("factor_previous_frame", Tag::Float(self.factor_previous_frame));
        c.set("had_effect_last_tick", Tag::Byte(self.had_effect_last_tick as i8));
        c
    }

    /// `FactorData.CODEC.parse(...).resultOrPartial(...)`: `padding_duration`
    /// requis non négatif ; les autres champs ont les valeurs par défaut du
    /// codec (`factor_start=0`, `factor_target=1`, `factor_current=0`,
    /// `ticks_active=0`, `factor_previous_frame=0`, `had_effect_last_tick=false`).
    fn from_nbt(tag: &Tag) -> Option<Self> {
        let padding_duration = tag.get("padding_duration").and_then(nbt_i32)?;
        if padding_duration < 0 {
            return None;
        }
        let factor_start = match tag.get("factor_start") {
            Some(v) => nbt_f32(v)?,
            None => 0.0,
        };
        let factor_target = match tag.get("factor_target") {
            Some(v) => nbt_f32(v)?,
            None => 1.0,
        };
        let factor_current = match tag.get("factor_current") {
            Some(v) => nbt_f32(v)?,
            None => 0.0,
        };
        let ticks_active = match tag.get("ticks_active") {
            Some(v) => {
                let n = nbt_i32(v)?;
                if n < 0 {
                    return None;
                }
                n
            }
            None => 0,
        };
        let factor_previous_frame = match tag.get("factor_previous_frame") {
            Some(v) => nbt_f32(v)?,
            None => 0.0,
        };
        let had_effect_last_tick = match tag.get("had_effect_last_tick") {
            Some(v) => nbt_bool(v)?,
            None => false,
        };
        Some(Self {
            padding_duration,
            factor_start,
            factor_target,
            factor_current,
            ticks_active,
            factor_previous_frame,
            had_effect_last_tick,
        })
    }
}

/// Charge récursivement un `MobEffectInstance` (`loadSpecifiedEffect`,
/// l.285-312) pour un identifiant d'effet déjà résolu.
fn load_effect_chain(id: &str, tag: &Tag) -> Option<EffectChain> {
    let amplifier = tag
        .get("Amplifier")
        .and_then(nbt_i32)
        .unwrap_or(0)
        .max(0);
    let duration = tag.get("Duration").and_then(nbt_i32).unwrap_or(0);
    let ambient = tag
        .get("Ambient")
        .and_then(nbt_bool)
        .unwrap_or(false);
    let show_particles = tag
        .get("ShowParticles")
        .and_then(nbt_bool)
        .unwrap_or(true);
    let show_icon = tag.get("ShowIcon").and_then(nbt_bool).unwrap_or(show_particles);
    let hidden = match tag.get("HiddenEffect") {
        Some(Tag::Compound(_)) => {
            tag.get("HiddenEffect")
                .and_then(|h| load_effect_chain(id, h))
                .map(Box::new)
        }
        _ => None,
    };
    let factor = match tag.get("FactorCalculationData") {
        Some(Tag::Compound(_)) => tag.get("FactorCalculationData").and_then(FactorData::from_nbt),
        _ => None,
    };
    Some(EffectChain {
        head: ActiveEffect {
            id: id.to_string(),
            amplifier,
            duration,
            ambient,
            show_particles,
            show_icon,
        },
        factor,
        hidden,
    })
}

/// Collection d'effets actifs, sans doublon d'`id`, chacun portant sa chaîne
/// `hiddenEffect` (`MobEffectInstance`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveEffects {
    effects: Vec<EffectChain>,
}

impl ActiveEffects {
    /// Ajoute un effet, ou fusionne avec l'instance existante de même `id`
    /// (`MobEffectInstance.update`, chaîne `hiddenEffect` comprise).
    pub fn add(&mut self, effect: ActiveEffect) {
        if let Some(existing) = self.effects.iter_mut().find(|e| e.head.id == effect.id) {
            existing.update(&effect);
        } else {
            // `MobEffectInstance` crée ses `FactorData` à la construction ;
            // `update` ne touche pas au `FactorData` de l'instance existante.
            let factor = default_factor(&effect.id);
            self.effects.push(EffectChain::single(effect, factor));
        }
    }

    /// Retire l'effet `id` ; retourne `true` s'il était présent.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.effects.len();
        self.effects.retain(|e| e.head.id != id);
        self.effects.len() != before
    }

    /// Dissipe **tous** les effets (lait Vanilla, `LivingEntity.removeAllEffects`).
    pub fn clear(&mut self) {
        self.effects.clear();
    }

    /// Un tick : décrémente les durées de toute la chaîne `hiddenEffect`
    /// (`MobEffectInstance.tickDownDuration` récursif), bascule sur l'effet
    /// caché si la durée visible atteint 0, et retire l'effet si plus rien ne
    /// reste (`LivingEntity.tickEffects`). Les effets infinis `-1` restent.
    ///
    /// Le `FactorData` de Darkness avance après la décrémentation et un
    /// éventuel relais, comme `MobEffectInstance.tick`
    /// (`factorData.ifPresent(tick)` a lieu même au dernier tick, avant le
    /// retrait par `LivingEntity.tickEffects`).
    pub fn tick(&mut self) {
        for chain in &mut self.effects {
            chain.tick();
        }
        // `duration == -1` survit ; 0 (ou négatif invalide ≠ -1) est retiré.
        self.effects.retain(|c| c.head.has_remaining_duration());
    }

    /// Effet actif d'`id`, s'il existe (instance visible, sans `hiddenEffect`).
    pub fn get(&self, id: &str) -> Option<&ActiveEffect> {
        self.effects.iter().find(|e| e.head.id == id).map(|e| &e.head)
    }

    /// Premier `hiddenEffect` de l'effet `id` (s'il existe).
    pub fn hidden_effect(&self, id: &str) -> Option<&ActiveEffect> {
        self.effects
            .iter()
            .find(|e| e.head.id == id)
            .and_then(|e| e.hidden.as_ref())
            .map(|h| &h.head)
    }

    /// Chaîne des `hiddenEffect` de l'effet `id` (du plus proche au plus
    /// lointain), pour diagnostic/tests.
    pub fn hidden_chain(&self, id: &str) -> Vec<&ActiveEffect> {
        let mut out = Vec::new();
        let mut current = self
            .effects
            .iter()
            .find(|e| e.head.id == id)
            .and_then(|e| e.hidden.as_deref());
        while let Some(chain) = current {
            out.push(&chain.head);
            current = chain.hidden.as_deref();
        }
        out
    }

    /// Longueur de la chaîne `hiddenEffect` de l'effet `id` (0 = aucun).
    pub fn hidden_count(&self, id: &str) -> usize {
        self.effects
            .iter()
            .find(|e| e.head.id == id)
            .map_or(0, EffectChain::hidden_len)
    }

    /// Effet actif d'`id` (mutation, outils/tests).
    pub fn get_mut_for_test(&mut self, id: &str) -> Option<&mut ActiveEffect> {
        self.effects.iter_mut().find(|e| e.head.id == id).map(|e| &mut e.head)
    }

    /// Itère sur les effets actifs (ordre d'insertion), pour le HUD.
    pub fn iter(&self) -> impl Iterator<Item = &ActiveEffect> {
        self.effects.iter().map(|c| &c.head)
    }

    /// `MobEffectInstance.save` de chaque effet actif, dans une `ListTag`
    /// (`ActiveEffects` d'une entité vivante, `LivingEntity.addAdditionalSaveData`
    /// l.668-674) : `HiddenEffect` est sérialisé récursivement et
    /// `FactorCalculationData` porte le `FactorData` de Darkness. Un effet dont
    /// l'identifiant n'est pas dans le registre Vanilla 1..33 est omis.
    pub fn to_nbt(&self) -> Tag {
        let items = self
            .effects
            .iter()
            .filter_map(|chain| chain.to_nbt())
            .collect();
        Tag::List {
            elem_type: 10,
            items,
        }
    }

    /// `LivingEntity.readAdditionalSaveData` (l.695-704) + `MobEffectInstance.load`
    /// (l.279-312) : relit la liste `ActiveEffects`. Les identifiants inconnus
    /// sont ignorés (`MobEffect.byId` nul), `Amplifier` est borné à ≥ 0,
    /// `ShowParticles` absent vaut vrai et `ShowIcon` hérite de `ShowParticles`.
    pub fn from_nbt(tag: &Tag) -> Self {
        let mut effects = Self::default();
        let Some(items) = tag.as_list() else {
            return effects;
        };
        for item in items {
            let Some(id) = item.get("Id").and_then(nbt_i32) else {
                continue;
            };
            let Some(name) = crate::minecraft_data::mob_effect_name(id) else {
                continue;
            };
            let id = format!("minecraft:{name}");
            let Some(chain) = load_effect_chain(&id, item) else {
                continue;
            };
            // `activeEffects.put(effect, instance)` remplace l'entrée de même
            // effet (pas de fusion).
            effects.effects.retain(|e| e.head.id != id);
            effects.effects.push(chain);
        }
        effects
    }

    /// Facteur Darkness interpolé au tick de rendu (`FactorData.getFactor`).
    /// 0.0 sans effet (ou sans `FactorData`, ce qui n'arrive pas en 1.20.1).
    pub fn darkness_factor(&self, partial: f32) -> f32 {
        self.effects
            .iter()
            .find(|e| e.head.id == DARKNESS_EFFECT_ID)
            .and_then(|e| e.factor.as_ref())
            .map(|f| f.get_factor(partial))
            .unwrap_or(0.0)
    }

    /// Accès de test au `FactorData` de Darkness visible.
    pub fn darkness_factor_data(&self) -> Option<&FactorData> {
        self.effects
            .iter()
            .find(|e| e.head.id == DARKNESS_EFFECT_ID)
            .and_then(|e| e.factor.as_ref())
    }

    /// Accès de test au `FactorData` d'un maillon `hiddenEffect` de Darkness
    /// (index 0 = premier caché).
    pub fn hidden_darkness_factor_data(&self, index: usize) -> Option<&FactorData> {
        let mut current = self
            .effects
            .iter()
            .find(|e| e.head.id == DARKNESS_EFFECT_ID)
            .and_then(|e| e.hidden.as_deref());
        for _ in 0..index {
            current = current.and_then(|c| c.hidden.as_deref());
        }
        current.and_then(|c| c.factor.as_ref())
    }

    /// `MobEffectUtil.addEffectToPlayersAround` : ajoute l'instance seulement si
    /// le joueur n'a pas Darkness, porte un amplificateur inférieur (impossible
    /// ici, amplificateur 0) ou si l'instance restante `endsWithin(200 - 1)`.
    pub fn should_refresh_darkness(&self) -> bool {
        match self.get(DARKNESS_EFFECT_ID) {
            None => true,
            Some(effect) => {
                effect.amplifier < 0
                    || effect.ends_within(DARKNESS_EFFECT_REFRESH_THRESHOLD - 1)
            }
        }
    }
}

// ── Effets de statut : modificateurs d'attributs / mécaniques 1.20.1 ────────
/// Identifiants de registre des effets traités ici.
pub const HASTE_EFFECT: &str = "minecraft:haste";
pub const MINING_FATIGUE_EFFECT: &str = "minecraft:mining_fatigue";
pub const CONDUIT_POWER_EFFECT: &str = "minecraft:conduit_power";
pub const STRENGTH_EFFECT: &str = "minecraft:strength";
pub const WEAKNESS_EFFECT: &str = "minecraft:weakness";
pub const RESISTANCE_EFFECT: &str = "minecraft:resistance";
pub const HEALTH_BOOST_EFFECT: &str = "minecraft:health_boost";
pub const DOLPHINS_GRACE_EFFECT: &str = "minecraft:dolphins_grace";
pub const JUMP_BOOST_EFFECT: &str = "minecraft:jump_boost";
pub const LEVITATION_EFFECT: &str = "minecraft:levitation";
pub const SLOW_FALLING_EFFECT: &str = "minecraft:slow_falling";
pub const INVISIBILITY_EFFECT: &str = "minecraft:invisibility";
pub const NIGHT_VISION_EFFECT: &str = "minecraft:night_vision";
pub const HUNGER_EFFECT: &str = "minecraft:hunger";
pub const GLOWING_EFFECT: &str = "minecraft:glowing";
pub const LUCK_EFFECT: &str = "minecraft:luck";
pub const UNLUCK_EFFECT: &str = "minecraft:unluck";

/// Amplificateur maximal (0 = niveau I) parmi `ids`, `None` si absent.
fn max_amplifier(effects: &ActiveEffects, ids: &[&str]) -> Option<i32> {
    ids.iter()
        .filter_map(|id| effects.get(id))
        .map(|effect| effect.amplifier.max(0))
        .max()
}

/// `Player.getDestroySpeed` : multiplicateur Haste / Conduit Power / Mining
/// Fatigue (1.20.1, `MobEffectUtil.hasDigSpeed` + table `DIG_SLOWDOWN`).
///
/// Haste et Conduit Power partagent le même maximum d'amplificateur :
/// `× (1 + 0,2 × (amp + 1))`. Mining Fatigue multiplie ensuite par
/// `0,3 / 0,09 / 0,0027 / 8,1×10⁻⁴` (amplificateurs 0 / 1 / 2 / ≥ 3).
pub fn dig_speed_multiplier(effects: &ActiveEffects) -> f32 {
    let mut f = 1.0f32;
    if let Some(amplifier) = max_amplifier(effects, &[HASTE_EFFECT, CONDUIT_POWER_EFFECT]) {
        f *= 1.0 + 0.2 * (amplifier + 1) as f32;
    }
    if let Some(effect) = effects.get(MINING_FATIGUE_EFFECT) {
        let factor = match effect.amplifier {
            0 => 0.3,
            1 => 0.09,
            2 => 0.0027,
            _ => 8.1e-4,
        };
        f *= factor;
    }
    f
}

/// Modificateur d'`ATTACK_SPEED` : Haste `+0,1` par niveau et Mining Fatigue
/// `−0,1` par niveau (`MobEffects.DIG_SPEED` / `DIG_SLOWDOWN`,
/// `AttributeModifier.Operation.MULTIPLY_TOTAL`). Borné à 0.
pub fn attack_speed_multiplier(effects: &ActiveEffects) -> f32 {
    let mut multiplier = 1.0f32;
    if let Some(effect) = effects.get(HASTE_EFFECT) {
        multiplier *= 1.0 + 0.1 * (effect.amplifier.max(0) + 1) as f32;
    }
    if let Some(effect) = effects.get(MINING_FATIGUE_EFFECT) {
        multiplier *= (1.0 - 0.1 * (effect.amplifier.max(0) + 1) as f32).max(0.0);
    }
    multiplier.max(0.0)
}

/// `EnchantmentHelper.getDamageBonus` / `AttackDamageMobEffect` : Strength
/// `+3 × (amp + 1)`, Weakness `−4 × (amp + 1)` (attribut `ATTACK_DAMAGE`,
/// `ADDITION`). Les deux modificateurs s'additionnent.
pub fn attack_damage_modifier(effects: &ActiveEffects) -> f32 {
    let mut modifier = 0.0f32;
    if let Some(effect) = effects.get(STRENGTH_EFFECT) {
        modifier += 3.0 * (effect.amplifier.max(0) + 1) as f32;
    }
    if let Some(effect) = effects.get(WEAKNESS_EFFECT) {
        modifier -= 4.0 * (effect.amplifier.max(0) + 1) as f32;
    }
    modifier
}

/// `LivingEntity.getDamageAfterMagicAbsorb` : Résistance réduit les dégâts de
/// `5 % × (amp + 1)` (`(25 − 5 × niveau) / 25`), plancher 0.
pub fn resistance_damage_multiplier(effects: &ActiveEffects) -> f32 {
    effects.get(RESISTANCE_EFFECT).map_or(1.0, |effect| {
        let reduction = 5 * (effect.amplifier.max(0) + 1);
        ((25 - reduction) as f32 / 25.0).max(0.0)
    })
}

/// `HealthBoostMobEffect` : `+4 × (amp + 1)` PV maximaux.
pub fn health_boost_bonus(effects: &ActiveEffects) -> f32 {
    effects
        .get(HEALTH_BOOST_EFFECT)
        .map_or(0.0, |effect| 4.0 * (effect.amplifier.max(0) + 1) as f32)
}

/// Niveau (`amp + 1`) de Lévitation, 0 si absent.
pub fn levitation_level(effects: &ActiveEffects) -> i32 {
    effects
        .get(LEVITATION_EFFECT)
        .map_or(0, |effect| effect.amplifier.max(0) + 1)
}

/// Décalage de seuil de chute (`LivingEntity.calculateFallDamage`) offert par
/// `MobEffects.JUMP` : `amplifier + 1` (0 si absent), soustrait à la distance.
pub fn jump_boost_fall_bonus(effects: &ActiveEffects) -> f32 {
    effects
        .get(JUMP_BOOST_EFFECT)
        .map_or(0.0, |effect| (effect.amplifier.max(0) + 1) as f32)
}

/// `Entity.hasEffect(MobEffects.DOLPHINS_GRACE)`.
pub fn has_dolphins_grace(effects: &ActiveEffects) -> bool {
    effects.get(DOLPHINS_GRACE_EFFECT).is_some()
}

/// `Entity.hasEffect(MobEffects.INVISIBILITY)`.
pub fn is_invisible(effects: &ActiveEffects) -> bool {
    effects.get(INVISIBILITY_EFFECT).is_some()
}

/// `Entity.hasEffect(MobEffects.NIGHT_VISION)`.
pub fn has_night_vision(effects: &ActiveEffects) -> bool {
    effects.get(NIGHT_VISION_EFFECT).is_some()
}

/// Modificateur de l'attribut `generic.luck` : Luck `+1 × (amp + 1)` et
/// Unluck `−1 × (amp + 1)` (`MobEffects.LUCK`/`UNLUCK`,
/// `AttributeModifier.Operation.ADDITION`). Les deux modificateurs
/// s'additionnent, comme `MobEffect.addAttributeModifiers`.
pub fn luck_modifier(effects: &ActiveEffects) -> f64 {
    let mut modifier = 0.0f64;
    if let Some(effect) = effects.get(LUCK_EFFECT) {
        modifier += (effect.amplifier.max(0) + 1) as f64;
    }
    if let Some(effect) = effects.get(UNLUCK_EFFECT) {
        modifier -= (effect.amplifier.max(0) + 1) as f64;
    }
    modifier
}

/// `PotionUtils.getColor(Collection<MobEffectInstance>)` pour les effets
/// actifs d'une entité (`LivingEntity.updateInvisibilityStatus` →
/// `DATA_EFFECT_COLOR_ID`) : moyenne pondérée par `amplifier + 1` des couleurs
/// des effets **visibles** (`show_particles`). Sans effet actif ou sans effet
/// visible, renvoie `0` (aucune particule, cf. `removeEffectParticles`).
pub fn living_entity_effect_color(effects: &ActiveEffects) -> u32 {
    if effects.iter().next().is_none() {
        return 0;
    }
    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;
    let mut weight = 0i32;
    for effect in effects.iter() {
        if !effect.show_particles {
            continue;
        }
        let Some(id) = crate::minecraft_data::mob_effect_id(&effect.id) else {
            continue;
        };
        let color = crate::minecraft_data::mob_effect_color(id);
        let level = effect.amplifier.max(0) + 1;
        r += (level * ((color >> 16) & 255) as i32) as f32 / 255.0;
        g += (level * ((color >> 8) & 255) as i32) as f32 / 255.0;
        b += (level * (color & 255) as i32) as f32 / 255.0;
        weight += level;
    }
    if weight == 0 {
        return 0;
    }
    let r = (r / weight as f32 * 255.0) as i32;
    let g = (g / weight as f32 * 255.0) as i32;
    let b = (b / weight as f32 * 255.0) as i32;
    ((r << 16) | (g << 8) | b) as u32
}

/// `LivingEntity.areAllEffectsAmbient(Collection)` : vrai si tous les effets
/// **visibles** sont ambiants (un effet invisible n'empêche pas le mode
/// ambiant). Une liste vide renvoie vrai, comme la boucle Java.
pub fn all_effects_ambient(effects: &ActiveEffects) -> bool {
    effects
        .iter()
        .filter(|effect| effect.show_particles)
        .all(|effect| effect.ambient)
}

/// `MobEffect.applyEffectTick` (HUNGER) : `0,005 × (amp + 1)` d'exhaustion par
/// tick ; 0 sans effet.
pub fn hunger_exhaustion_per_tick(effects: &ActiveEffects) -> f32 {
    effects.get(HUNGER_EFFECT).map_or(0.0, |effect| {
        0.005 * (effect.amplifier.max(0) + 1) as f32
    })
}

/// `new MobEffectInstance(MobEffects.DARKNESS, 260, 0, false, false)` :
/// amplificateur 0, non ambiant, sans particules, icône visible (défaut).
pub fn darkness_instance() -> ActiveEffect {
    ActiveEffect {
        id: DARKNESS_EFFECT_ID.to_string(),
        amplifier: 0,
        duration: DARKNESS_EFFECT_DURATION,
        ambient: false,
        show_particles: false,
        show_icon: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(id: &str, amplifier: i32, duration: i32) -> ActiveEffect {
        ActiveEffect {
            id: id.to_string(),
            amplifier,
            duration,
            ambient: false,
            show_particles: true,
            show_icon: true,
        }
    }

    /// Luck/Unluck : modificateur `+1 × (amp + 1)` / `−1 × (amp + 1)` sur
    /// `generic.luck`, les deux s'additionnent (`MobEffects.LUCK`/`UNLUCK`).
    #[test]
    fn luck_et_unluck_modifient_attribut_luck() {
        use crate::entity::effect::{luck_modifier, LUCK_EFFECT, UNLUCK_EFFECT};
        let mut effects = ActiveEffects::default();
        assert_eq!(luck_modifier(&effects), 0.0);
        effects.add(effect(LUCK_EFFECT, 0, 100));
        assert_eq!(luck_modifier(&effects), 1.0);
        effects.add(effect(LUCK_EFFECT, 1, 100));
        assert_eq!(luck_modifier(&effects), 2.0);
        effects.add(effect(UNLUCK_EFFECT, 0, 100));
        assert_eq!(luck_modifier(&effects), 1.0);
        effects.add(effect(UNLUCK_EFFECT, 2, 100));
        assert_eq!(luck_modifier(&effects), -1.0);
    }

    /// Ajout puis fusion : le plus fort l'emporte, la durée la plus longue est
    /// conservée, et il n'y a jamais deux fois le même `id`.
    #[test]
    fn add_et_fusion() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 100));
        assert_eq!(effects.iter().count(), 1);
        assert_eq!(effects.get("minecraft:speed").unwrap().amplifier, 0);
        assert_eq!(effects.get("minecraft:speed").unwrap().duration, 100);

        // Plus fort mais plus court : l'amplificateur et la durée du nouveau
        // gagnent (`MobEffectInstance.update`, branche `amplifier >`).
        effects.add(effect("minecraft:speed", 1, 50));
        let speed = effects.get("minecraft:speed").unwrap();
        assert_eq!(speed.amplifier, 1);
        assert_eq!(speed.duration, 50);
        assert_eq!(effects.iter().count(), 1);

        // Même amplificateur, plus long : la durée est rafraîchie.
        effects.add(effect("minecraft:speed", 1, 200));
        let speed = effects.get("minecraft:speed").unwrap();
        assert_eq!(speed.amplifier, 1);
        assert_eq!(speed.duration, 200);

        // Plus faible mais plus long : l'instance visible garde le niveau II et
        // sa durée ; le niveau I plus long est chaîné dans `hiddenEffect`.
        effects.add(effect("minecraft:speed", 0, 500));
        let speed = effects.get("minecraft:speed").unwrap();
        assert_eq!(speed.amplifier, 1);
        assert_eq!(speed.duration, 200);
        let hidden = effects.hidden_effect("minecraft:speed").unwrap();
        assert_eq!(hidden.amplifier, 0);
        assert_eq!(hidden.duration, 500);
        assert_eq!(effects.hidden_count("minecraft:speed"), 1);

        // Un autre identifiant s'ajoute séparément.
        effects.add(effect("minecraft:poison", 0, 60));
        assert_eq!(effects.iter().count(), 2);
    }

    /// L'infini est considéré comme la durée la plus longue, et n'est jamais
    /// écourté par une durée finie de même amplificateur.
    #[test]
    fn fusion_avec_duree_infinie() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:night_vision", 0, -1));
        effects.add(effect("minecraft:night_vision", 0, 1000));
        let nv = effects.get("minecraft:night_vision").unwrap();
        assert_eq!(nv.duration, -1);
        assert!(nv.is_infinite());

        // Un amplificateur supérieur remplace l'infini par sa propre durée.
        effects.add(effect("minecraft:night_vision", 1, 200));
        let nv = effects.get("minecraft:night_vision").unwrap();
        assert_eq!(nv.amplifier, 1);
        assert_eq!(nv.duration, 200);
    }

    /// `remove` indique si l'effet existait ; `get` renvoie `None` ensuite.
    #[test]
    fn remove_et_get() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 100));
        assert!(effects.remove("minecraft:speed"));
        assert!(!effects.remove("minecraft:speed"));
        assert!(effects.get("minecraft:speed").is_none());
        assert_eq!(effects.iter().count(), 0);
        assert!(!effects.remove("minecraft:inconnu"));
    }

    /// Durée finie : décrément d'un tick par appel, retrait à 0.
    #[test]
    fn tick_duree_finie() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 3));
        effects.tick();
        assert_eq!(effects.get("minecraft:speed").unwrap().duration, 2);
        effects.tick();
        assert_eq!(effects.get("minecraft:speed").unwrap().duration, 1);
        effects.tick();
        assert!(effects.get("minecraft:speed").is_none(), "retiré à 0");
        effects.tick();
        assert_eq!(effects.iter().count(), 0);
    }

    /// Durée infinie : jamais décrémentée ni retirée.
    #[test]
    fn tick_duree_infinie() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:night_vision", 0, -1));
        for _ in 0..1000 {
            effects.tick();
        }
        let nv = effects.get("minecraft:night_vision").unwrap();
        assert_eq!(nv.duration, -1);
        assert!(nv.is_infinite());
    }

    /// Mélange fini/infini : seul le fini disparaît.
    #[test]
    fn tick_melange_fini_et_infini() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 1));
        effects.add(effect("minecraft:night_vision", 0, -1));
        effects.tick();
        assert!(effects.get("minecraft:speed").is_none());
        assert!(effects.get("minecraft:night_vision").is_some());
        assert_eq!(effects.iter().count(), 1);
    }

    /// Les drapeaux d'affichage suivent l'effet qui rafraîchit l'instance.
    #[test]
    fn drapeaux_ambient_et_icone() {
        let mut effects = ActiveEffects::default();
        let mut beacon = effect("minecraft:haste", 0, 200);
        beacon.ambient = true;
        beacon.show_particles = false;
        beacon.show_icon = false;
        effects.add(beacon);
        let haste = effects.get("minecraft:haste").unwrap();
        assert!(haste.ambient);
        assert!(!haste.show_particles);
        assert!(!haste.show_icon);

        // Une instance plus longue et non ambiante remplace les drapeaux.
        effects.add(effect("minecraft:haste", 0, 400));
        let haste = effects.get("minecraft:haste").unwrap();
        assert!(!haste.ambient);
        assert!(haste.show_particles);
        assert!(haste.show_icon);
    }

    /// Lait : `removeAllEffects` vide la collection.
    #[test]
    fn clear_dissipe_tous_les_effets() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 1, 200));
        effects.add(effect("minecraft:night_vision", 0, -1));
        effects.clear();
        assert_eq!(effects.iter().count(), 0);
        assert!(effects.darkness_factor_data().is_none());
    }

    // ── Darkness (1.20.1) ──────────────────────────────────────────────────

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    /// `FactorData` : rampe 0 → 1 sur 22 ticks, puis retour 1 → 0 quand
    /// l'effet `endsWithin(22)` (durée ≤ 22).
    #[test]
    fn factor_data_rampe_entree_et_sortie() {
        let mut f = FactorData::new(22);
        close(f.factor_current(), 0.0);
        // Premier tick : `hadEffectLastTick` passe à vrai, la rampe démarre.
        f.tick(260, false);
        close(f.factor_current(), 0.0);
        for _ in 0..21 {
            f.tick(260, false);
        }
        close(f.factor_current(), 21.0 / 22.0);
        f.tick(260, false);
        close(f.factor_current(), 1.0);

        // À durée 22, `endsWithin(22)` vrai : cible 0, rampe descendante.
        f.tick(22, false);
        close(f.factor_current(), 1.0);
        for _ in 0..21 {
            f.tick(22, false);
        }
        close(f.factor_current(), 1.0 / 22.0);
        f.tick(22, false);
        close(f.factor_current(), 0.0);
    }

    /// `getFactor(partial)` interpole la valeur de la frame précédente.
    #[test]
    fn factor_data_interpolation_partielle() {
        let mut f = FactorData::new(22);
        for _ in 0..23 {
            f.tick(260, false);
        }
        close(f.factor_current(), 1.0);
        // previous = 21/22, current = 1.
        close(f.get_factor(0.5), (21.0 / 22.0 + 1.0) * 0.5);
        close(f.get_factor(1.0), 1.0);
    }

    /// Durée infinie : la rampe ne redescend jamais.
    #[test]
    fn factor_data_duree_infinie() {
        let mut f = FactorData::new(22);
        for _ in 0..100 {
            f.tick(-1, true);
        }
        close(f.factor_current(), 1.0);
    }

    /// Darkness : durée 260, amplification 0, sans particules, icône visible.
    #[test]
    fn darkness_instance_vanilla() {
        let instance = darkness_instance();
        assert_eq!(instance.id, DARKNESS_EFFECT_ID);
        assert_eq!(instance.duration, 260);
        assert_eq!(instance.amplifier, 0);
        assert!(!instance.ambient);
        assert!(!instance.show_particles);
        assert!(instance.show_icon);

        let mut effects = ActiveEffects::default();
        effects.add(instance);
        assert!(effects.darkness_factor_data().is_some());
        close(effects.darkness_factor(1.0), 0.0);
        for _ in 0..23 {
            effects.tick();
        }
        close(effects.darkness_factor(1.0), 1.0);
        // `LivingEntity.tickEffects` retire à 0 ; le facteur aussi.
        for _ in 0..260 {
            effects.tick();
        }
        assert!(effects.get(DARKNESS_EFFECT_ID).is_none());
        assert!(effects.darkness_factor_data().is_none());
        close(effects.darkness_factor(1.0), 0.0);
    }

    /// Modificateurs d'attributs des effets 1.20.1 : Haste/Conduit Power,
    /// Mining Fatigue, Force/Faiblesse, Résistance, Health Boost.
    #[test]
    fn modificateurs_d_effets_vanilla() {
        let none = ActiveEffects::default();
        close(dig_speed_multiplier(&none), 1.0);
        close(attack_speed_multiplier(&none), 1.0);
        close(attack_damage_modifier(&none), 0.0);
        close(resistance_damage_multiplier(&none), 1.0);
        assert_eq!(health_boost_bonus(&none), 0.0);

        let mut haste = ActiveEffects::default();
        haste.add(effect(HASTE_EFFECT, 0, 200));
        close(dig_speed_multiplier(&haste), 1.2);
        close(attack_speed_multiplier(&haste), 1.1);
        haste.add(effect(HASTE_EFFECT, 2, 200));
        // Fusion : amplificateur 2 conservé.
        close(dig_speed_multiplier(&haste), 1.6);
        close(attack_speed_multiplier(&haste), 1.3);

        let mut conduit = ActiveEffects::default();
        conduit.add(effect(CONDUIT_POWER_EFFECT, 0, 200));
        close(dig_speed_multiplier(&conduit), 1.2);
        close(attack_speed_multiplier(&conduit), 1.0,);

        let mut fatigue = ActiveEffects::default();
        fatigue.add(effect(MINING_FATIGUE_EFFECT, 0, 200));
        close(dig_speed_multiplier(&fatigue), 0.3);
        close(attack_speed_multiplier(&fatigue), 0.9);
        fatigue.add(effect(MINING_FATIGUE_EFFECT, 1, 200));
        close(dig_speed_multiplier(&fatigue), 0.09);
        fatigue.add(effect(MINING_FATIGUE_EFFECT, 2, 200));
        close(dig_speed_multiplier(&fatigue), 0.0027);
        fatigue.add(effect(MINING_FATIGUE_EFFECT, 3, 200));
        close(dig_speed_multiplier(&fatigue), 8.1e-4);
        close(attack_speed_multiplier(&fatigue), 0.6);

        let mut strength = ActiveEffects::default();
        strength.add(effect(STRENGTH_EFFECT, 0, 200));
        close(attack_damage_modifier(&strength), 3.0);
        strength.add(effect(STRENGTH_EFFECT, 1, 200));
        close(attack_damage_modifier(&strength), 6.0);
        let mut weakness = ActiveEffects::default();
        weakness.add(effect(WEAKNESS_EFFECT, 0, 200));
        close(attack_damage_modifier(&weakness), -4.0);
        weakness.add(effect(STRENGTH_EFFECT, 0, 200));
        close(attack_damage_modifier(&weakness), -1.0);

        let mut resistance = ActiveEffects::default();
        resistance.add(effect(RESISTANCE_EFFECT, 0, 200));
        close(resistance_damage_multiplier(&resistance), 0.8);
        resistance.add(effect(RESISTANCE_EFFECT, 1, 200));
        close(resistance_damage_multiplier(&resistance), 0.6);
        resistance.add(effect(RESISTANCE_EFFECT, 4, 200));
        close(resistance_damage_multiplier(&resistance), 0.0);

        let mut boost = ActiveEffects::default();
        boost.add(effect(HEALTH_BOOST_EFFECT, 1, 200));
        close(health_boost_bonus(&boost), 8.0);
        assert_eq!(levitation_level(&none), 0);
        assert!(!has_dolphins_grace(&none));
        assert!(!is_invisible(&none));
        assert!(!has_night_vision(&none));
        assert_eq!(hunger_exhaustion_per_tick(&none), 0.0);

        let mut misc = ActiveEffects::default();
        misc.add(effect(LEVITATION_EFFECT, 1, 200));
        misc.add(effect(DOLPHINS_GRACE_EFFECT, 0, 200));
        misc.add(effect(INVISIBILITY_EFFECT, 0, 200));
        misc.add(effect(NIGHT_VISION_EFFECT, 0, 200));
        misc.add(effect(HUNGER_EFFECT, 1, 200));
        assert_eq!(levitation_level(&misc), 2);
        assert!(has_dolphins_grace(&misc));
        assert!(is_invisible(&misc));
        assert!(has_night_vision(&misc));
        close(hunger_exhaustion_per_tick(&misc), 0.01);
    }

    /// `MobEffectUtil.addEffectToPlayersAround(..., 200)` : ne rafraîchit que
    /// si l'instance restante est ≤ 199 ticks.
    #[test]
    fn darkness_rafraichissement_seulement_pres_de_fin() {
        let mut effects = ActiveEffects::default();
        assert!(effects.should_refresh_darkness());
        effects.add(darkness_instance()); // 260
        assert!(!effects.should_refresh_darkness());
        effects.get_mut_for_test(DARKNESS_EFFECT_ID).unwrap().duration = 200;
        assert!(!effects.should_refresh_darkness());
        effects.get_mut_for_test(DARKNESS_EFFECT_ID).unwrap().duration = 199;
        assert!(effects.should_refresh_darkness());
        effects.remove(DARKNESS_EFFECT_ID);
        assert!(effects.should_refresh_darkness());
    }

    // ── hiddenEffect (`MobEffectInstance.update` / `tick`) ────────────────

    /// Un effet plus fort mais plus court passe devant ; l'ancien devient
    /// `hiddenEffect` et prend le relais à l'expiration (les deux durées
    /// décrémentent ensemble, `tickDownDuration` récursif).
    #[test]
    fn hidden_effect_plus_fort_plus_court_puis_relais() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 100));
        effects.add(effect("minecraft:speed", 1, 50));
        let visible = effects.get("minecraft:speed").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 50));
        let hidden = effects.hidden_effect("minecraft:speed").unwrap();
        assert_eq!((hidden.amplifier, hidden.duration), (0, 100));
        assert_eq!(effects.hidden_count("minecraft:speed"), 1);

        for _ in 0..49 {
            effects.tick();
        }
        let visible = effects.get("minecraft:speed").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 1));
        assert_eq!(
            effects.hidden_effect("minecraft:speed").unwrap().duration,
            51
        );

        // 50ᵉ tick : l'instance visible expire, le caché prend le relais avec
        // sa durée déjà décrémentée (100 - 50 = 50).
        effects.tick();
        let visible = effects.get("minecraft:speed").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (0, 50));
        assert!(effects.hidden_effect("minecraft:speed").is_none());
        assert_eq!(effects.hidden_count("minecraft:speed"), 0);

        for _ in 0..49 {
            effects.tick();
        }
        assert_eq!(effects.get("minecraft:speed").unwrap().duration, 1);
        effects.tick();
        assert!(effects.get("minecraft:speed").is_none());
    }

    /// Trois niveaux imbriqués : un effet plus fort remplace le visible et
    /// insère l'ancien devant la chaîne cachée existante (ordre 2 → 1 → 0).
    #[test]
    fn hidden_effect_chaine_de_trois_niveaux() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:strength", 0, 300));
        effects.add(effect("minecraft:strength", 1, 200));
        effects.add(effect("minecraft:strength", 2, 100));

        let visible = effects.get("minecraft:strength").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (2, 100));
        let chain: Vec<(i32, i32)> = effects
            .hidden_chain("minecraft:strength")
            .iter()
            .map(|e| (e.amplifier, e.duration))
            .collect();
        assert_eq!(chain, vec![(1, 200), (0, 300)]);
        assert_eq!(effects.hidden_count("minecraft:strength"), 2);

        for _ in 0..100 {
            effects.tick();
        }
        let visible = effects.get("minecraft:strength").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 100));
        let chain: Vec<(i32, i32)> = effects
            .hidden_chain("minecraft:strength")
            .iter()
            .map(|e| (e.amplifier, e.duration))
            .collect();
        assert_eq!(chain, vec![(0, 200)]);

        for _ in 0..100 {
            effects.tick();
        }
        let visible = effects.get("minecraft:strength").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (0, 100));
        assert_eq!(effects.hidden_count("minecraft:strength"), 0);

        for _ in 0..99 {
            effects.tick();
        }
        assert_eq!(effects.get("minecraft:strength").unwrap().duration, 1);
        effects.tick();
        assert!(effects.get("minecraft:strength").is_none());
    }

    /// Un effet plus faible mais plus long ne prolonge pas le visible : il est
    /// chaîné (ou mis à jour) dans `hiddenEffect`, récursivement.
    #[test]
    fn hidden_effect_plus_faible_plus_long_et_mise_a_jour_recursive() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 1, 100));
        effects.add(effect("minecraft:speed", 0, 500));
        let visible = effects.get("minecraft:speed").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 100));
        let hidden = effects.hidden_effect("minecraft:speed").unwrap();
        assert_eq!((hidden.amplifier, hidden.duration), (0, 500));

        // Plus court que le caché : ignoré (pas de nouvelle entrée).
        effects.add(effect("minecraft:speed", 0, 300));
        assert_eq!(effects.hidden_count("minecraft:speed"), 1);
        assert_eq!(
            effects.hidden_effect("minecraft:speed").unwrap().duration,
            500
        );

        // Plus long à amplificateur égal : met à jour le caché existant.
        effects.add(effect("minecraft:speed", 0, 800));
        assert_eq!(effects.hidden_count("minecraft:speed"), 1);
        assert_eq!(
            effects.hidden_effect("minecraft:speed").unwrap().duration,
            800
        );
        assert_eq!(effects.get("minecraft:speed").unwrap().duration, 100);

        // Plus fort mais plus long : aucun caché supplémentaire.
        let mut other = ActiveEffects::default();
        other.add(effect("minecraft:haste", 0, 100));
        other.add(effect("minecraft:haste", 1, 200));
        let visible = other.get("minecraft:haste").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 200));
        assert_eq!(other.hidden_count("minecraft:haste"), 0);
    }

    /// Un effet fini plus fort remplace un visible infini et le range en caché :
    /// à l'expiration du fini, l'infini reprend la main (durée jamais décrémentée).
    #[test]
    fn hidden_effect_relais_vers_infini() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:night_vision", 0, -1));
        effects.add(effect("minecraft:night_vision", 1, 200));
        let visible = effects.get("minecraft:night_vision").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (1, 200));
        let hidden = effects.hidden_effect("minecraft:night_vision").unwrap();
        assert_eq!((hidden.amplifier, hidden.duration), (0, -1));

        for _ in 0..200 {
            effects.tick();
        }
        let visible = effects.get("minecraft:night_vision").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (0, -1));
        assert!(visible.is_infinite());
        assert_eq!(effects.hidden_count("minecraft:night_vision"), 0);
        for _ in 0..1000 {
            effects.tick();
        }
        assert_eq!(effects.get("minecraft:night_vision").unwrap().duration, -1);
    }

    /// Un effet existant infini n'est jamais « plus court » : un ajout de même
    /// amplificateur ne le remplace pas ; les drapeaux suivent `update`.
    #[test]
    fn update_drapeaux_et_infini() {
        let mut effects = ActiveEffects::default();
        let mut beacon = effect("minecraft:haste", 2, 100);
        beacon.ambient = true;
        beacon.show_particles = false;
        beacon.show_icon = false;
        effects.add(beacon);
        // Plus faible et plus court, non ambiant : la durée/amplificateur ne
        // changent pas, mais `ambient` est effacé et les drapeaux recopiés.
        effects.add(effect("minecraft:haste", 0, 50));
        let visible = effects.get("minecraft:haste").unwrap();
        assert_eq!((visible.amplifier, visible.duration), (2, 100));
        assert!(!visible.ambient);
        assert!(visible.show_particles);
        assert!(visible.show_icon);
        assert_eq!(effects.hidden_count("minecraft:haste"), 0);

        let mut other = ActiveEffects::default();
        other.add(effect("minecraft:night_vision", 0, -1));
        other.add(effect("minecraft:night_vision", 0, 1000));
        let visible = other.get("minecraft:night_vision").unwrap();
        assert_eq!(visible.duration, -1);
        assert_eq!(other.hidden_count("minecraft:night_vision"), 0);
    }

    /// NBT : `MobEffectInstance.save` (`Id` Int, `Amplifier` Byte, `Duration`
    /// Int, drapeaux Byte, `HiddenEffect` Compound récursif) et `load`.
    #[test]
    fn hidden_effect_nbt_aller_retour() {
        let mut effects = ActiveEffects::default();
        effects.add(effect("minecraft:speed", 0, 300));
        effects.add(effect("minecraft:speed", 1, 200));
        effects.add(effect("minecraft:speed", 2, 100));
        let mut night = effect("minecraft:night_vision", 1, 400);
        night.ambient = true;
        night.show_particles = false;
        night.show_icon = false;
        effects.add(night);

        let tag = effects.to_nbt();
        let items = tag.as_list().expect("liste ActiveEffects");
        assert_eq!(items.len(), 2);

        let speed = &items[0];
        assert_eq!(speed.get("Id").and_then(Tag::as_i32), Some(1));
        assert_eq!(speed.get("Amplifier").and_then(Tag::as_i8), Some(2));
        assert_eq!(speed.get("Duration").and_then(Tag::as_i32), Some(100));
        assert_eq!(speed.get("Ambient").and_then(Tag::as_i8), Some(0));
        assert_eq!(speed.get("ShowParticles").and_then(Tag::as_i8), Some(1));
        assert_eq!(speed.get("ShowIcon").and_then(Tag::as_i8), Some(1));

        let hidden1 = speed.get("HiddenEffect").expect("HiddenEffect 1");
        assert_eq!(hidden1.get("Id").and_then(Tag::as_i32), Some(1));
        assert_eq!(hidden1.get("Amplifier").and_then(Tag::as_i8), Some(1));
        assert_eq!(hidden1.get("Duration").and_then(Tag::as_i32), Some(200));
        let hidden2 = hidden1.get("HiddenEffect").expect("HiddenEffect 2");
        assert_eq!(hidden2.get("Amplifier").and_then(Tag::as_i8), Some(0));
        assert_eq!(hidden2.get("Duration").and_then(Tag::as_i32), Some(300));
        assert!(hidden2.get("HiddenEffect").is_none());

        let night_tag = &items[1];
        assert_eq!(night_tag.get("Id").and_then(Tag::as_i32), Some(16));
        assert_eq!(night_tag.get("Amplifier").and_then(Tag::as_i8), Some(1));
        assert_eq!(night_tag.get("Ambient").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            night_tag.get("ShowParticles").and_then(Tag::as_i8),
            Some(0)
        );
        assert_eq!(night_tag.get("ShowIcon").and_then(Tag::as_i8), Some(0));

        let parsed = ActiveEffects::from_nbt(&tag);
        assert_eq!(parsed, effects);
        assert_eq!(parsed.hidden_count("minecraft:speed"), 2);

        // Valeurs par défaut / bornage de `loadSpecifiedEffect` : amplificateur
        // négatif borné à 0, ShowParticles=true si absent, ShowIcon hérite de
        // ShowParticles, identifiant inconnu ignoré.
        let mut minimal = Tag::Compound(vec![
            ("Id".to_string(), Tag::Int(19)), // poison
            ("Amplifier".to_string(), Tag::Byte(-5)),
            ("Duration".to_string(), Tag::Int(42)),
            (
                "HiddenEffect".to_string(),
                Tag::Compound(vec![
                    ("Id".to_string(), Tag::Int(19)),
                    ("Amplifier".to_string(), Tag::Byte(1)),
                    ("Duration".to_string(), Tag::Int(7)),
                    ("ShowParticles".to_string(), Tag::Byte(0)),
                ]),
            ),
        ]);
        let hidden_unknown = Tag::Compound(vec![
            ("Id".to_string(), Tag::Int(999)),
            ("Duration".to_string(), Tag::Int(10)),
        ]);
        let parsed = ActiveEffects::from_nbt(&Tag::List {
            elem_type: 10,
            items: vec![
                minimal.clone(),
                hidden_unknown,
            ],
        });
        let poison = parsed.get("minecraft:poison").unwrap();
        assert_eq!(poison.amplifier, 0);
        assert_eq!(poison.duration, 42);
        assert!(!poison.ambient);
        assert!(poison.show_particles);
        assert!(poison.show_icon);
        let hidden = parsed.hidden_effect("minecraft:poison").unwrap();
        assert_eq!(hidden.amplifier, 1);
        assert_eq!(hidden.duration, 7);
        assert!(!hidden.show_particles);
        assert!(!hidden.show_icon, "ShowIcon hérite de ShowParticles");
        assert_eq!(parsed.iter().count(), 1);

        minimal.set("ShowParticles", Tag::Byte(0));
        minimal.set("ShowIcon", Tag::Byte(1));
        let parsed = ActiveEffects::from_nbt(&Tag::List {
            elem_type: 10,
            items: vec![minimal],
        });
        let poison = parsed.get("minecraft:poison").unwrap();
        assert!(!poison.show_particles);
        assert!(poison.show_icon);
    }

    /// Un visible à durée 0 avec un `HiddenEffect` n'entre pas dans la branche
    /// `hasRemainingDuration` de `tick` : il est retiré sans relais (Vanilla).
    #[test]
    fn hidden_effect_duree_zero_sans_relais() {
        let tag = Tag::List {
            elem_type: 10,
            items: vec![Tag::Compound(vec![
                ("Id".to_string(), Tag::Int(1)),
                ("Duration".to_string(), Tag::Int(0)),
                (
                    "HiddenEffect".to_string(),
                    Tag::Compound(vec![
                        ("Id".to_string(), Tag::Int(1)),
                        ("Duration".to_string(), Tag::Int(100)),
                    ]),
                ),
            ])],
        };
        let mut effects = ActiveEffects::from_nbt(&tag);
        assert_eq!(effects.hidden_count("minecraft:speed"), 1);
        effects.tick();
        assert!(effects.get("minecraft:speed").is_none());
    }

    /// Le `FactorData` propre à un `hiddenEffect` de Darkness est sérialisé
    /// dans le compound imbriqué et promu avec le maillon au relais.
    #[test]
    fn hidden_darkness_factor_data_conserve_et_promu() {
        let mut effects = ActiveEffects::default();
        effects.add(darkness_instance());
        for _ in 0..30 {
            effects.tick();
        }
        effects.add(effect(DARKNESS_EFFECT_ID, 1, 30));
        assert_eq!(effects.hidden_count(DARKNESS_EFFECT_ID), 1);
        assert!(effects.darkness_factor_data().is_some());
        assert!(effects.hidden_darkness_factor_data(0).is_some());
        let tag = effects.to_nbt();
        let item = &tag.as_list().unwrap()[0];
        let hidden = item.get("HiddenEffect").expect("HiddenEffect");
        assert!(
            hidden.get("FactorCalculationData").is_some(),
            "rampe du maillon caché sérialisée"
        );
        let parsed = ActiveEffects::from_nbt(&tag);
        assert_eq!(parsed, effects);
        assert!(parsed.hidden_darkness_factor_data(0).is_some());

        // Relais : la rampe du maillon caché (jamais avancée tant que cachée)
        // devient la rampe visible et avance à partir de cet état.
        let mut after = parsed;
        for _ in 0..31 {
            after.tick();
        }
        assert_eq!(after.get(DARKNESS_EFFECT_ID).map(|e| e.amplifier), Some(0));
        let promoted = after.darkness_factor_data().expect("facteur promu");
        assert!(
            (promoted.factor_current() - 1.0 / 22.0).abs() < 1e-4,
            "premier tick de la rampe promue : {}",
            promoted.factor_current()
        );
    }

    /// `FactorCalculationData` de Darkness : écrit dans `to_nbt` et relu par
    /// `from_nbt` (mêmes champs que le codec de `FactorData`).
    #[test]
    fn darkness_factor_data_nbt_aller_retour() {
        let mut effects = ActiveEffects::default();
        effects.add(darkness_instance());
        for _ in 0..10 {
            effects.tick();
        }
        let tag = effects.to_nbt();
        let item = &tag.as_list().unwrap()[0];
        assert_eq!(item.get("Id").and_then(Tag::as_i32), Some(33));
        let factor = item.get("FactorCalculationData").expect("factor NBT");
        assert_eq!(factor.get("padding_duration").and_then(Tag::as_i32), Some(22));
        // Premier tick : `had_effect_last_tick` passe vrai et remet
        // `ticks_active` à 0 ; les 9 ticks suivants l'incrémentent.
        assert_eq!(factor.get("ticks_active").and_then(Tag::as_i32), Some(9));

        let parsed = ActiveEffects::from_nbt(&tag);
        assert_eq!(parsed, effects);
        assert!(parsed.darkness_factor_data().is_some());
        // Sans `FactorCalculationData`, Darkness relu n'a pas de FactorData
        // (`loadSpecifiedEffect` passe `Optional.empty()`).
        let bare = Tag::List {
            elem_type: 10,
            items: vec![Tag::Compound(vec![
                ("Id".to_string(), Tag::Int(33)),
                ("Duration".to_string(), Tag::Int(100)),
            ])],
        };
        let parsed = ActiveEffects::from_nbt(&bare);
        assert!(parsed.get(DARKNESS_EFFECT_ID).is_some());
        assert!(parsed.darkness_factor_data().is_none());
    }

    /// `LivingEntity.updateInvisibilityStatus` : couleur moyenne pondérée des
    /// effets visibles, effets sans particules ignorés, aucun visible → 0.
    #[test]
    fn couleur_des_particules_d_effet_d_entite() {
        let mut effects = ActiveEffects::default();
        assert_eq!(living_entity_effect_color(&effects), 0);
        assert!(all_effects_ambient(&effects));
        effects.add(effect("minecraft:speed", 0, 200));
        assert_eq!(living_entity_effect_color(&effects), 3_402_751);
        assert!(!all_effects_ambient(&effects));
        // Deux effets visibles : moyenne pondérée par (amp + 1).
        effects.add(effect("minecraft:poison", 1, 200));
        let c_speed = crate::minecraft_data::mob_effect_color(1);
        let c_poison = crate::minecraft_data::mob_effect_color(19);
        let r = (((c_speed >> 16) & 255) as f32 * 1.0
            + ((c_poison >> 16) & 255) as f32 * 2.0)
            / 3.0;
        let g = (((c_speed >> 8) & 255) as f32
            + ((c_poison >> 8) & 255) as f32 * 2.0)
            / 3.0;
        let b = (((c_speed & 255) as f32)
            + ((c_poison & 255) as f32 * 2.0))
            / 3.0;
        let expected = ((r as i32) << 16) | ((g as i32) << 8) | (b as i32);
        assert_eq!(living_entity_effect_color(&effects), expected as u32);
        // Un effet ambiant seul passe en mode ambiant ; un visible non ambiant
        // le désactive.
        let mut beacon = ActiveEffects::default();
        beacon.add(ActiveEffect {
            ambient: true,
            ..effect("minecraft:haste", 0, 200)
        });
        assert!(all_effects_ambient(&beacon));
        beacon.add(effect("minecraft:speed", 0, 200));
        assert!(!all_effects_ambient(&beacon));
        // Effet sans particules : ignoré dans la couleur et dans l'ambiance.
        let mut hidden = ActiveEffects::default();
        hidden.add(ActiveEffect {
            show_particles: false,
            ambient: false,
            ..effect("minecraft:haste", 2, 200)
        });
        assert_eq!(living_entity_effect_color(&hidden), 0);
        assert!(all_effects_ambient(&hidden));
        hidden.add(ActiveEffect {
            ambient: true,
            ..effect("minecraft:speed", 0, 200)
        });
        assert_eq!(
            living_entity_effect_color(&hidden),
            crate::minecraft_data::mob_effect_color(1)
        );
        assert!(all_effects_ambient(&hidden));
    }
}
