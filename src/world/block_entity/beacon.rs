//! Bloc de balise (`net.minecraft.world.level.block.entity.BeaconBlockEntity`,
//! 1.20.1) : niveau de pyramide, effets choisis, faisceau et tick.
//!
//! Porté de `BeaconBlockEntity.java` :
//!   · `BEACON_EFFECTS` : les quatre niveaux d'effets (`Speed`/`Haste`,
//!     `Resistance`/`Jump Boost`, `Strength`, `Regeneration`) ;
//!   · `updateBase` : pyramide de 1 à 4 niveaux de `#beacon_base_blocks` ;
//!   · `applyEffects` : portée `levels * 10 + 10`, durée `(9 + levels * 2) * 20`
//!     ticks, amplificateur II quand niveau 4 et effet primaire = secondaire ;
//!   · `BeaconBeamSection` : segments de faisceau colorés par le verre teinté
//!     au-dessus de la balise (`BeaconBeamBlock`).
//!
//! Le tick du registre (`BlockEntity::tick`) n'a pas d'accès au monde : la
//! partie qui lit la pyramide/le faisceau est appelée par `App` (qui tient le
//! verrou du monde) via les fonctions pures de ce module.

use crate::entity::effect::ActiveEffect;

/// `BeaconBlockEntity.MAX_LEVELS`.
pub const MAX_LEVELS: i32 = 4;

/// IDs `MobEffects` des six effets de balise (`MobEffect.getId`).
pub const MOVEMENT_SPEED: i32 = 1;
pub const DIG_SPEED: i32 = 3;
pub const DAMAGE_BOOST: i32 = 5;
pub const JUMP: i32 = 8;
pub const REGENERATION: i32 = 10;
pub const DAMAGE_RESISTANCE: i32 = 11;

/// `BeaconBlockEntity.BEACON_EFFECTS` : `[tier][slot]`.
pub static BEACON_EFFECTS: [&[i32]; 4] = [
    &[MOVEMENT_SPEED, DIG_SPEED],
    &[DAMAGE_RESISTANCE, JUMP],
    &[DAMAGE_BOOST],
    &[REGENERATION],
];

/// `BeaconBlockEntity.VALID_EFFECTS` : effets acceptés depuis le NBT/le menu.
pub fn is_valid_effect(id: i32) -> bool {
    BEACON_EFFECTS
        .iter()
        .flat_map(|row| row.iter())
        .any(|&e| e == id)
}

/// `MobEffect.byId` restreint aux effets de balise
/// (`BeaconBlockEntity.getValidEffectById`).
pub fn valid_effect(id: i32) -> Option<i32> {
    is_valid_effect(id).then_some(id)
}

/// Identifiant de registre Vanilla (`minecraft:speed`…).
pub fn effect_key(id: i32) -> Option<&'static str> {
    Some(match id {
        MOVEMENT_SPEED => "minecraft:speed",
        DIG_SPEED => "minecraft:haste",
        DAMAGE_RESISTANCE => "minecraft:resistance",
        JUMP => "minecraft:jump_boost",
        DAMAGE_BOOST => "minecraft:strength",
        REGENERATION => "minecraft:regeneration",
        _ => return None,
    })
}

/// Clé de traduction (`effect.minecraft.speed`…) de l'effet.
pub fn effect_translation_key(id: i32) -> Option<&'static str> {
    Some(match id {
        MOVEMENT_SPEED => "effect.minecraft.speed",
        DIG_SPEED => "effect.minecraft.haste",
        DAMAGE_RESISTANCE => "effect.minecraft.resistance",
        JUMP => "effect.minecraft.jump_boost",
        DAMAGE_BOOST => "effect.minecraft.strength",
        REGENERATION => "effect.minecraft.regeneration",
        _ => return None,
    })
}

/// Un segment de faisceau (`BeaconBlockEntity.BeaconBeamSection`) : couleur
/// `DyeColor.getTextureDiffuseColors` et hauteur en blocs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamSection {
    pub color: [f32; 3],
    pub height: i32,
}

impl BeamSection {
    fn new(color: [f32; 3]) -> Self {
        Self { color, height: 1 }
    }

    fn increase(&mut self) {
        self.height += 1;
    }
}

/// État d'une balise (`BeaconBlockEntity`).
///
/// `beam_sections`/`checking_beam_sections`/`last_check_y`/`effect_timer` sont
/// **runtime** (non persistés, comme Vanilla : seuls `Levels`, `Primary` et
/// `Secondary` sont écrits en NBT).
#[derive(Debug, Clone, PartialEq)]
pub struct BeaconState {
    /// `levels` : 0 à 4.
    pub levels: i32,
    /// Effet primaire choisi (`primaryPower`), ID `MobEffects`.
    pub primary: Option<i32>,
    /// Effet secondaire choisi (`secondaryPower`).
    pub secondary: Option<i32>,
    /// Segments du faisceau (`beamSections`), publiés au commit du balayage.
    pub beam_sections: Vec<BeamSection>,
    /// Segments en cours de balayage (`checkingBeamSections` côté Vanilla) :
    /// construits par tranches de 10 blocs par tick avant d'être publiés.
    pub checking_beam_sections: Vec<BeamSection>,
    /// Dernier Y vérifié (`lastCheckY`, balayage incrémental Vanilla :
    /// `min_build_height - 1` au démarrage/au commit).
    pub last_check_y: i32,
    /// Compteur interne : ticks restants avant le prochain rafraîchissement
    /// `gameTime % 80 == 0` (pyramide, effets, son d'ambiance).
    pub effect_timer: i32,
}

impl Default for BeaconState {
    fn default() -> Self {
        Self {
            levels: 0,
            primary: None,
            secondary: None,
            beam_sections: Vec::new(),
            checking_beam_sections: Vec::new(),
            last_check_y: i32::MIN,
            effect_timer: 0,
        }
    }
}

/// Sons émis par `BeaconBlockEntity.tick`/`playSound` (catégorie `BLOCKS`,
/// volume 1, pitch 1, position du bloc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeaconSound {
    /// `block.beacon.activate` (transition `levels > 0` au commit du faisceau).
    Activate,
    /// `block.beacon.deactivate` (transition inverse).
    Deactivate,
    /// `block.beacon.ambient` (toutes les 80 ticks quand la balise est active).
    Ambient,
    /// `block.beacon.power_select` (`ContainerData.set` d'un effet avec un
    /// faisceau non vide).
    PowerSelect,
}

impl BeaconSound {
    /// Nom `sounds.json` du son.
    pub fn sound_name(self) -> &'static str {
        match self {
            BeaconSound::Activate => "block.beacon.activate",
            BeaconSound::Deactivate => "block.beacon.deactivate",
            BeaconSound::Ambient => "block.beacon.ambient",
            BeaconSound::PowerSelect => "block.beacon.power_select",
        }
    }
}

/// Résultat d'un tick de balise (consommé par l'app : sons, effets,
/// advancement `construct_beacon`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeaconTickOutcome {
    /// Sons à jouer à la position de la balise, dans l'ordre de `tick`.
    pub sounds: Vec<BeaconSound>,
    /// Vrai si `gameTime % 80 == 0`, `levels > 0` et faisceau non vide :
    /// l'app applique [`apply_effects`] aux joueurs dans la portée.
    pub apply_effects: bool,
    /// Niveau de la balise quand `CONSTRUCT_BEACON` doit être déclenché
    /// (`!flag && flag1` au commit du faisceau), à condition qu'un joueur soit
    /// dans l'AABB `inflate(10, 5, 10)` autour du bloc (`BeaconBlockEntity.tick`
    /// l. 175).
    pub construct_beacon: Option<i32>,
}

impl BeaconState {
    pub fn new(levels: i32) -> Self {
        Self {
            levels: levels.clamp(0, MAX_LEVELS),
            ..Self::default()
        }
    }

    /// Faisceau visible (`getBeamSections` : vide quand `levels == 0`).
    pub fn beam_active(&self) -> bool {
        self.levels > 0 && !self.beam_sections.is_empty()
    }

    /// Couleur du faisceau : couleur du **dernier** segment (celui qui s'étend
    /// jusqu'à `MAX_RENDER_Y`, verre au-dessus de la balise), blanc par défaut
    /// (`BeaconBlock.getColor` = `DyeColor.WHITE`).
    pub fn beam_color(&self) -> [f32; 3] {
        self.beam_sections
            .last()
            .map(|s| s.color)
            .unwrap_or([1.0, 1.0, 1.0])
    }

    /// Hauteur de rendu du faisceau (sommet du dernier tube), 0 sans faisceau.
    ///
    /// `BeaconRenderer.render` rend chaque section à partir de la somme des
    /// hauteurs précédentes, et donne à la **dernière** une longueur de
    /// `MAX_RENDER_Y` (1024) : le sommet vaut donc
    /// `Σ hauteurs sauf la dernière + 1024`.
    pub fn render_height(&self) -> f32 {
        if !self.beam_active() {
            return 0.0;
        }
        let n = self.beam_sections.len();
        let base: i32 = self
            .beam_sections
            .iter()
            .take(n.saturating_sub(1))
            .map(|s| s.height)
            .sum();
        base as f32 + crate::render::block_entity::BEACON_MAX_RENDER_Y
    }

    /// Le menu peut-il proposer l'effet `id` au tier `tier` ?
    pub fn effect_unlocked(&self, tier: usize, _id: i32) -> bool {
        (tier as i32) < self.levels
    }
}

/// Le bloc est-il une balise (`Blocks.BEACON`) ?
pub fn is_beacon_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "beacon"
}

/// `UpdateShape`/`BeaconBlockEntity.updateBase` : nombre de niveaux complets
/// de `#beacon_base_blocks` sous la balise (0 à 4).
///
/// `get_block(x, y, z)` retourne l'ID de bloc du monde. La pyramide Vanilla
/// exige un carré plein de `(2*j + 1)²` blocs au niveau `y - j`, pour
/// `j = 1..=4`.
pub fn update_base<F>(get_block: F, x: i32, y: i32, z: i32, min_y: i32) -> i32
where
    F: Fn(i32, i32, i32) -> u16,
{
    let mut levels = 0;
    for j in 1..=MAX_LEVELS {
        let layer_y = y - j;
        if layer_y < min_y {
            break;
        }
        let mut complete = true;
        'scan: for bx in (x - j)..=(x + j) {
            for bz in (z - j)..=(z + j) {
                if !crate::world::gen::tags::is_in_tag(
                    "beacon_base_blocks",
                    get_block(bx, layer_y, bz),
                ) {
                    complete = false;
                    break 'scan;
                }
            }
        }
        if !complete {
            break;
        }
        levels = j;
    }
    levels
}

/// Couleur `DyeColor.getTextureDiffuseColors` du verre teinté (ou de la
/// balise, blanc), `None` si le bloc n'est pas un `BeaconBeamBlock`.
pub fn beam_block_color(name: &str) -> Option<[f32; 3]> {
    if name == "beacon" {
        return Some(dye_color("white"));
    }
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let color = short
        .strip_suffix("_stained_glass_pane")
        .or_else(|| short.strip_suffix("_stained_glass"))?;
    Some(dye_color(color))
}

/// `DyeColor` : couleur RGB normalisée (`color` du constructeur / 255).
pub fn dye_color(name: &str) -> [f32; 3] {
    let rgb: u32 = match name {
        "white" => 16383998,
        "orange" => 16351261,
        "magenta" => 13061821,
        "light_blue" => 3847130,
        "yellow" => 16701501,
        "lime" => 8439583,
        "pink" => 15961002,
        "gray" => 4673362,
        "light_gray" => 10329495,
        "cyan" => 1481884,
        "purple" => 8991416,
        "blue" => 3949738,
        "brown" => 8606770,
        "green" => 6192150,
        "red" => 11546150,
        "black" => 1908001,
        _ => 16777215,
    };
    [
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
    ]
}

/// Un bloc non-`BeaconBeamBlock` arrête-t-il le faisceau ?
/// `BlockState.getLightBlock(...) >= 15 && !BEDROCK`. Sans registre de rendu
/// initialisé (tests isolés), repli sur le nom : tout sauf l'air et les fluides
/// bloque.
fn blocks_beam(id: u16, name: &str) -> bool {
    if name == "bedrock" {
        return false;
    }
    if crate::registry::is_ready() {
        return crate::registry::is_opaque(id);
    }
    !matches!(name, "air" | "cave_air" | "void_air" | "water" | "lava")
}

/// `BeaconBlockEntity.tick` : recalcule les segments du faisceau au-dessus de
/// la balise (`checkingBeamSections`). `max_y` inclusif (limite de construction
/// - 1).
///
/// Un bloc non-`BeaconBeamBlock` laisse passer le faisceau tant qu'il est
/// transparent (`lightBlock < 15`, béton…), sinon le faisceau s'arrête.
pub fn beam_sections<F>(get_block: F, x: i32, y: i32, z: i32, max_y: i32) -> Vec<BeamSection>
where
    F: Fn(i32, i32, i32) -> u16,
{
    let mut sections: Vec<BeamSection> = Vec::new();
    for by in y..=max_y {
        let id = get_block(x, by, z);
        let name = crate::minecraft_data::block_name(id);
        if let Some(color) = beam_block_color(name) {
            // `checkingBeamSections.size() <= 1` : le bloc de balise lui-même
            // ouvre la liste, puis le premier verre teinté crée un nouveau
            // segment (couleur pleine). Au-delà, même couleur = hauteur +1,
            // couleur différente = moyenne des deux couleurs.
            if sections.len() <= 1 {
                sections.push(BeamSection::new(color));
            } else if let Some(last) = sections.last_mut() {
                if last.color == color {
                    last.increase();
                } else {
                    let mixed = [
                        (last.color[0] + color[0]) / 2.0,
                        (last.color[1] + color[1]) / 2.0,
                        (last.color[2] + color[2]) / 2.0,
                    ];
                    sections.push(BeamSection::new(mixed));
                }
            }
        } else if sections.is_empty() || blocks_beam(id, name) {
            sections.clear();
            break;
        } else if let Some(last) = sections.last_mut() {
            last.increase();
        }
    }
    sections
}

/// `BeaconBlockEntity.tick` (1.20.1) : un tick de balise fidèle.
///
/// - **balayage incrémental du faisceau** (`checkingBeamSections`, 10 blocs par
///   tick, `lastCheckY`), commit quand `lastCheckY >= world_surface_y` (remise
///   à `min_y - 1`), sons `activate`/`deactivate` et déclenchement
///   `construct_beacon` sur la transition `levels > 0` ;
/// - **pyramide et effets toutes les 80 ticks** (`gameTime % 80 == 0`) : la
///   pyramide n'est recalculée que si un faisceau est déjà publié (`!beamSections
///   .isEmpty()`), puis `apply_effects` + son `ambient` si `levels > 0` et
///   faisceau non vide ;
/// - les blocs sont lus par **état** (`get_state`), le filtre de lumière utilise
///   `BlockState.getLightBlock >= 15` (`state_light_filter`), borné au monde
///   (`min_y`, `world_surface_y`).
///
/// Écart documenté : `beacon.playSound` est publié dans
/// [`BeaconTickOutcome::sounds`] (l'app le joue via `AudioEngine::play_named`,
/// catégorie `Blocks`, volume 1, pitch 1) ; `setRemoved` (son de désactivation
/// à la casse du bloc) n'est pas émis ici.
pub fn tick_beacon<F>(
    state: &mut BeaconState,
    game_time: i64,
    get_state: &F,
    x: i32,
    y: i32,
    z: i32,
    world_surface_y: i32,
    min_y: i32,
) -> BeaconTickOutcome
where
    F: Fn(i32, i32, i32) -> u16,
{
    use crate::world::block::block_of_state;
    use crate::world::chunk::light::state_light_filter;

    let mut out = BeaconTickOutcome::default();
    let mut checking = std::mem::take(&mut state.checking_beam_sections);
    let mut last_check_y = state.last_check_y;
    let mut by = if last_check_y < y {
        checking.clear();
        last_check_y = y - 1;
        y
    } else {
        last_check_y + 1
    };
    let mut current = (!checking.is_empty()).then(|| checking.len() - 1);
    // `for (i1 = 0; i1 < 10 && blockpos.getY() <= l; ++i1)`.
    for _ in 0..10 {
        if by > world_surface_y {
            break;
        }
        let block_state = get_state(x, by, z);
        let block = block_of_state(block_state);
        let name = crate::minecraft_data::block_name(block);
        if let Some(color) = beam_block_color(name) {
            if checking.len() <= 1 {
                checking.push(BeamSection::new(color));
                current = Some(checking.len() - 1);
            } else if let Some(idx) = current {
                if checking[idx].color == color {
                    checking[idx].increase();
                } else {
                    let last_color = checking[idx].color;
                    let mixed = [
                        (last_color[0] + color[0]) / 2.0,
                        (last_color[1] + color[1]) / 2.0,
                        (last_color[2] + color[2]) / 2.0,
                    ];
                    checking.push(BeamSection::new(mixed));
                    current = Some(checking.len() - 1);
                }
            }
        } else if current.is_none() || (state_light_filter(block_state) >= 15 && name != "bedrock")
        {
            checking.clear();
            current = None;
            last_check_y = world_surface_y;
            break;
        } else if let Some(idx) = current {
            checking[idx].increase();
        }
        by += 1;
        last_check_y += 1;
    }

    let previous_levels = state.levels;
    if game_time.rem_euclid(80) == 0 {
        if !state.beam_sections.is_empty() {
            state.levels = update_base(
                |bx, by, bz| block_of_state(get_state(bx, by, bz)),
                x,
                y,
                z,
                min_y,
            );
        }
        if state.levels > 0 && !state.beam_sections.is_empty() {
            out.apply_effects = true;
            out.sounds.push(BeaconSound::Ambient);
        }
    }

    if last_check_y >= world_surface_y {
        last_check_y = min_y - 1;
        let was_active = previous_levels > 0;
        state.beam_sections = std::mem::take(&mut checking);
        let is_active = state.levels > 0;
        if !was_active && is_active {
            out.sounds.push(BeaconSound::Activate);
            out.construct_beacon = Some(state.levels);
        } else if was_active && !is_active {
            out.sounds.push(BeaconSound::Deactivate);
        }
    }
    state.checking_beam_sections = checking;
    state.last_check_y = last_check_y;
    state.effect_timer = {
        let rem = game_time.rem_euclid(80);
        if rem == 0 {
            80
        } else {
            (80 - rem) as i32
        }
    };
    out
}

/// Portée des effets (`applyEffects` : `levels * 10 + 10`).
pub fn effect_range(levels: i32) -> f64 {
    (levels.clamp(0, MAX_LEVELS) * 10 + 10) as f64
}

/// Durée des effets en ticks (`(9 + levels * 2) * 20`).
pub fn effect_duration(levels: i32) -> i32 {
    (9 + levels.clamp(0, MAX_LEVELS) * 2) * 20
}

/// `applyEffects` : effets appliqués aux joueurs dans la portée.
///
/// Vanilla : effet primaire d'amplificateur `1` (niveau II) quand `levels >= 4`
/// et `primary == secondary`, sinon `0` ; l'effet secondaire (niveau 4,
/// différent de l'primaire) est appliqué en plus, amplificateur `0`.
pub fn apply_effects(levels: i32, primary: Option<i32>, secondary: Option<i32>) -> Vec<ActiveEffect> {
    let Some(primary) = primary else {
        return Vec::new();
    };
    let levels = levels.clamp(0, MAX_LEVELS);
    if levels <= 0 {
        return Vec::new();
    }
    let duration = effect_duration(levels);
    let amplifier = if levels >= 4 && Some(primary) == secondary {
        1
    } else {
        0
    };
    let mut out = Vec::new();
    if let Some(key) = effect_key(primary) {
        out.push(ActiveEffect {
            id: key.to_string(),
            amplifier,
            duration,
            ambient: true,
            show_particles: true,
            show_icon: true,
        });
    }
    if levels >= 4 && Some(primary) != secondary {
        if let Some(second) = secondary.and_then(effect_key) {
            out.push(ActiveEffect {
                id: second.to_string(),
                amplifier: 0,
                duration,
                ambient: true,
                show_particles: true,
                show_icon: true,
            });
        }
    }
    out
}

/// `applyEffects` : la position du joueur est-elle dans la boîte de la balise
/// (`AABB(pos).inflate(range)` étendue de `height` vers le haut) ?
pub fn player_in_range(
    player: [f64; 3],
    beacon: (i32, i32, i32),
    levels: i32,
    world_height: i32,
) -> bool {
    let range = effect_range(levels);
    let (x, y, z) = (beacon.0 as f64, beacon.1 as f64, beacon.2 as f64);
    let min = [x - range, y - range, z - range];
    // `AABB(pos).inflate(range)` porte la borne haute à `y + 1 + range`,
    // puis `expandTowards(0, getHeight(), 0)` ajoute la hauteur du monde.
    let max = [
        x + 1.0 + range,
        y + 1.0 + range + world_height as f64,
        z + 1.0 + range,
    ];
    player[0] >= min[0]
        && player[0] <= max[0]
        && player[1] >= min[1]
        && player[1] <= max[1]
        && player[2] >= min[2]
        && player[2] <= max[2]
}

/// `ItemTags.BEACON_PAYMENT_ITEMS` : fer, or, diamant, émeraude, lingot de
/// netherite. Le tag chargé est prioritaire ; repli sur la liste Vanilla
/// documentée si les tags d'items ne sont pas disponibles.
pub fn is_payment_item(stack: crate::inventory::ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    let Some(name) = crate::container::furnace::stack_name(stack) else {
        return false;
    };
    if let Some(items) = crate::minecraft_data::tag_items("beacon_payment_items") {
        if let Some(item_id) = crate::minecraft_data::item_id_by_name(name) {
            if items.iter().any(|&id| id == item_id) {
                return true;
            }
        }
    }
    matches!(
        name,
        "iron_ingot" | "gold_ingot" | "diamond" | "emerald" | "netherite_ingot"
    )
}

/// Enregistre l'état dans `data` (NBT Vanilla `Levels`/`Primary`/`Secondary`).
pub fn save_data(state: &BeaconState, data: &mut std::collections::HashMap<String, i64>) {
    data.insert("Levels".to_string(), state.levels as i64);
    data.insert(
        "Primary".to_string(),
        state.primary.unwrap_or(-1) as i64,
    );
    data.insert(
        "Secondary".to_string(),
        state.secondary.unwrap_or(-1) as i64,
    );
}

/// Relit l'état (`getValidEffectById` ignore les IDs inconnus).
pub fn load_data(data: &std::collections::HashMap<String, i64>) -> BeaconState {
    let effect = |key: &str| {
        data.get(key)
            .copied()
            .and_then(|v| i32::try_from(v).ok())
            .and_then(valid_effect)
    };
    BeaconState {
        levels: i32::try_from(data.get("Levels").copied().unwrap_or(0))
            .unwrap_or(0)
            .clamp(0, MAX_LEVELS),
        primary: effect("Primary"),
        secondary: effect("Secondary"),
        ..BeaconState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(map: &'static [(i32, i32, i32, &'static str)]) -> impl Fn(i32, i32, i32) -> u16 {
        move |x, y, z| {
            map.iter()
                .find(|(bx, by, bz, _)| *bx == x && *by == y && *bz == z)
                .map(|(_, _, _, n)| crate::minecraft_data::id_by_name(n).unwrap_or(0))
                .unwrap_or(0)
        }
    }

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// `updateBase` : chaque niveau exige le carré plein (2j+1)² du niveau
    /// `y - j`. Un trou ou un matériau étranger arrête la pyramide.
    #[test]
    fn pyramid_levels_count_complete_layers() {
        data();
        // Pyramide complète de 4 niveaux sous (0, 10, 0) : fer partout.
        let mut map: Vec<(i32, i32, i32, &'static str)> = Vec::new();
        for j in 1..=4 {
            for x in -j..=j {
                for z in -j..=j {
                    map.push((x, 10 - j, z, "iron_block"));
                }
            }
        }
        let leak = Box::leak(map.into_boxed_slice());
        assert_eq!(update_base(blocks(leak), 0, 10, 0, -64), 4);

        // Un bloc de terre au niveau 2 (premier balayage) : 1 seul niveau.
        let mut map2: Vec<(i32, i32, i32, &'static str)> = Vec::new();
        for x in -1..=1 {
            for z in -1..=1 {
                map2.push((x, 9, z, "iron_block"));
            }
        }
        for x in -2..=2 {
            for z in -2..=2 {
                map2.push((x, 8, z, if x == 2 && z == 0 { "dirt" } else { "gold_block" }));
            }
        }
        let leak2 = Box::leak(map2.into_boxed_slice());
        assert_eq!(update_base(blocks(leak2), 0, 10, 0, -64), 1);

        // Aucun bloc : niveau 0.
        assert_eq!(update_base(|_, _, _| 0, 0, 10, 0, -64), 0);

        // Matériaux du tag : tous acceptés (fer, or, diamant, émeraude, netherite).
        for (i, mat) in ["iron_block", "gold_block", "diamond_block", "emerald_block", "netherite_block"]
            .iter()
            .enumerate()
        {
            let map3: Vec<(i32, i32, i32, &'static str)> = (-1..=1)
                .flat_map(|x| (-1..=1).map(move |z| (x, 9, z, "iron_block")))
                .map(|(x, y, z, _)| (x + (i as i32) * 10, y, z, *mat))
                .collect();
            let leak3 = Box::leak(map3.into_boxed_slice());
            assert_eq!(
                update_base(blocks(leak3), (i as i32) * 10, 10, 0, -64),
                1,
                "{mat} accepté"
            );
        }
    }

    /// Portée, durée et amplificateur (`applyEffects`).
    #[test]
    fn effect_range_duration_and_amplifier() {
        assert_eq!(effect_range(1), 20.0);
        assert_eq!(effect_range(2), 30.0);
        assert_eq!(effect_range(3), 40.0);
        assert_eq!(effect_range(4), 50.0);
        assert_eq!(effect_duration(1), 220);
        assert_eq!(effect_duration(2), 260);
        assert_eq!(effect_duration(3), 300);
        assert_eq!(effect_duration(4), 340);

        // Niveau 1 : Speed I, 220 ticks, ambiant.
        let e = apply_effects(1, Some(MOVEMENT_SPEED), None);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].id, "minecraft:speed");
        assert_eq!(e[0].amplifier, 0);
        assert_eq!(e[0].duration, 220);
        assert!(e[0].ambient && e[0].show_particles);

        // Niveau 4, primaire = secondaire : amplificateur II, un seul effet.
        let e = apply_effects(4, Some(REGENERATION), Some(REGENERATION));
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].amplifier, 1);
        assert_eq!(e[0].duration, 340);

        // Niveau 4, deux effets différents : primaire I + secondaire I.
        let e = apply_effects(4, Some(MOVEMENT_SPEED), Some(REGENERATION));
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].id.as_str(), e[0].amplifier), ("minecraft:speed", 0));
        assert_eq!(
            (e[1].id.as_str(), e[1].amplifier),
            ("minecraft:regeneration", 0)
        );

        // Niveaux < 4 : le secondaire est ignoré.
        assert_eq!(apply_effects(3, Some(MOVEMENT_SPEED), Some(REGENERATION)).len(), 1);
        // Sans effet primaire : rien.
        assert!(apply_effects(4, None, Some(REGENERATION)).is_empty());
        // Niveau 0 : rien.
        assert!(apply_effects(0, Some(MOVEMENT_SPEED), None).is_empty());
    }

    /// Effets valides : `getValidEffectById` refuse hors de la table.
    #[test]
    fn valid_effects_match_vanilla_table() {
        data();
        assert_eq!(
            BEACON_EFFECTS,
            [&[MOVEMENT_SPEED, DIG_SPEED][..], &[DAMAGE_RESISTANCE, JUMP], &[DAMAGE_BOOST], &[REGENERATION]]
        );
        for id in [1, 3, 5, 8, 10, 11] {
            assert_eq!(valid_effect(id), Some(id));
            assert!(effect_key(id).is_some());
            assert!(effect_translation_key(id).is_some());
        }
        for id in [0, 2, 4, 6, 7, 9, 12, -1] {
            assert_eq!(valid_effect(id), None);
            assert!(effect_key(id).is_none());
        }
    }

    /// Faisceau : le bloc de balise ouvre la section, l'air l'allonge, le verre
    /// teinté change sa couleur, un bloc opaque supprime tout le faisceau
    /// (`checkingBeamSections.clear`). `levels == 0` = aucun faisceau.
    #[test]
    fn beam_sections_use_glass_color_and_stop_on_opaque() {
        data();
        let beacon = crate::minecraft_data::id_by_name("beacon").unwrap_or(0);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap_or(0);
        let red = crate::minecraft_data::id_by_name("red_stained_glass").unwrap_or(0);

        // Balise puis de l'air : section blanche vers le haut.
        let sections = beam_sections(
            move |_x, y, _z| if y == 10 { beacon } else { 0 },
            0,
            10,
            0,
            20,
        );
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].height, 11, "y=10..=20");
        assert_eq!(sections[0].color, dye_color("white"));

        // Verre rouge au-dessus : le segment qui s'étend prend sa couleur.
        let sections = beam_sections(
            move |_x, y, _z| match y {
                10 => beacon,
                11 => red,
                _ => 0,
            },
            0,
            10,
            0,
            20,
        );
        assert_eq!(sections.len(), 2);
        assert_eq!(sections.last().unwrap().color, dye_color("red"));

        // Bloc opaque n'importe où au-dessus : le faisceau est supprimé.
        let sections = beam_sections(
            move |_x, y, _z| match y {
                10 => beacon,
                13 => stone,
                _ => 0,
            },
            0,
            10,
            0,
            20,
        );
        assert!(sections.is_empty());

        let mut state = BeaconState::new(1);
        assert!(!state.beam_active());
        state.beam_sections = vec![BeamSection::new(dye_color("lime"))];
        assert!(state.beam_active());
        assert_eq!(state.beam_color(), dye_color("lime"));
        assert_eq!(state.render_height(), 1024.0);
        state.levels = 0;
        assert!(!state.beam_active());
    }

    /// Sections de faisceau empilées (`checkingBeamSections`) : le premier
    /// verre ouvre une section, un verre de couleur différente crée une section
    /// à la **moyenne** des deux couleurs, l'air allonge la section courante.
    #[test]
    fn beam_sections_stacked_glass_heights_and_colors() {
        data();
        let beacon = crate::minecraft_data::id_by_name("beacon").unwrap_or(0);
        let red = crate::minecraft_data::id_by_name("red_stained_glass").unwrap_or(0);
        let blue = crate::minecraft_data::id_by_name("blue_stained_glass").unwrap_or(0);

        // y=10 balise (blanc, h1), y=11 verre rouge (h1), y=12 air,
        // y=13 verre bleu (section moyenne), y=14..=20 air.
        let sections = beam_sections(
            move |_x, y, _z| match y {
                10 => beacon,
                11 => red,
                13 => blue,
                _ => 0,
            },
            0,
            10,
            0,
            20,
        );
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].height, 1, "bloc de balise");
        assert_eq!(sections[0].color, dye_color("white"));
        assert_eq!(sections[1].height, 2, "verre rouge + air y=12");
        assert_eq!(sections[1].color, dye_color("red"));
        let mixed = [
            (dye_color("red")[0] + dye_color("blue")[0]) / 2.0,
            (dye_color("red")[1] + dye_color("blue")[1]) / 2.0,
            (dye_color("red")[2] + dye_color("blue")[2]) / 2.0,
        ];
        assert_eq!(sections[2].height, 8, "verre bleu + air jusqu'à 20");
        assert_eq!(sections[2].color, mixed, "moyenne des deux verres");

        // Même verre deux fois de suite : une seule section allongée.
        let sections = beam_sections(
            move |_x, y, _z| match y {
                10 => beacon,
                11 | 12 => red,
                _ => 0,
            },
            0,
            10,
            0,
            20,
        );
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[1].height, 10, "rouge y=11..=20");
        assert_eq!(sections[1].color, dye_color("red"));

        // Hauteur de rendu : `Σ hauteurs sauf la dernière + MAX_RENDER_Y`.
        let mut state = BeaconState::new(1);
        state.beam_sections = sections;
        assert_eq!(state.render_height(), 1.0 + 1024.0);
        assert_eq!(state.beam_color(), dye_color("red"));
    }

    /// NBT : `Levels`, `Primary`, `Secondary` ; les IDs invalides sont ignorés.
    #[test]
    fn nbt_round_trip_and_invalid_effects() {
        let state = BeaconState {
            levels: 3,
            primary: Some(DIG_SPEED),
            secondary: Some(JUMP),
            ..BeaconState::new(0)
        };
        let mut data = std::collections::HashMap::new();
        save_data(&state, &mut data);
        let back = load_data(&data);
        assert_eq!(back.levels, 3);
        assert_eq!(back.primary, Some(DIG_SPEED));
        assert_eq!(back.secondary, Some(JUMP));

        let mut invalid = std::collections::HashMap::new();
        invalid.insert("Primary".to_string(), 99);
        invalid.insert("Secondary".to_string(), 2);
        invalid.insert("Levels".to_string(), 9);
        let back = load_data(&invalid);
        assert_eq!(back.primary, None, "id inconnu ignoré");
        assert_eq!(back.secondary, None, "slowness refusé");
        assert_eq!(back.levels, 4, "borné à MAX_LEVELS");
    }

    /// Paiement : seuls les items du tag sont acceptés.
    #[test]
    fn payment_items_follow_the_tag() {
        data();
        let item = |name: &str| {
            let id = crate::minecraft_data::item_id_u16(name).expect(name);
            crate::inventory::ItemStack::new_item(id, 1)
        };
        for name in ["iron_ingot", "gold_ingot", "diamond", "emerald", "netherite_ingot"] {
            assert!(is_payment_item(item(name)), "{name} accepté");
        }
        for name in ["stone", "wheat", "diamond_sword"] {
            assert!(!is_payment_item(item(name)), "{name} refusé");
        }
    }

    /// Le joueur est dans la boîte gonflée de `range` (verticalement toute la
    /// hauteur du monde).
    #[test]
    fn player_range_box() {
        assert!(player_in_range([0.5, 10.0, 0.5], (0, 10, 0), 1, 384));
        assert!(player_in_range([20.5, 300.0, 0.5], (0, 10, 0), 1, 384));
        assert!(!player_in_range([21.5, 10.0, 0.5], (0, 10, 0), 1, 384));
        // `AABB.inflate(range)` vertical : 10 - 20 = -10, donc -11 est dehors.
        assert!(player_in_range([0.5, -10.0, 0.5], (0, 10, 0), 1, 384));
        assert!(!player_in_range([0.5, -10.5, 0.5], (0, 10, 0), 1, 384));
    }
    /// `tick_beacon` : balayage incrémental 10 blocs/tick, commit au sommet,
    /// pyramide/effets sur `gameTime % 80 == 0`, sons activate/ambient.
    #[test]
    fn tick_incremental_beam_and_sounds() {
        data();
        use crate::minecraft_data::id_by_name;
        let beacon = crate::world::block::default_state(id_by_name("beacon").unwrap());
        let iron = crate::world::block::default_state(id_by_name("iron_block").unwrap());
        let mut state = BeaconState::default();
        // Pyramide niveau 1 sous (0, 10, 0) : fer à y=9.
        let get_block = move |x: i32, y: i32, z: i32| -> u16 {
            if x == 0 && z == 0 && y == 10 {
                beacon
            } else if y == 9 && (-1..=1).contains(&x) && (-1..=1).contains(&z) {
                iron
            } else {
                0
            }
        };
        // Faisceau long (surface 100) : blocs y=10..=100 (91 blocs) →
        // 10 ticks de balayage (10 blocs/tick, le dernier n'en lit qu'un).
        for t in 0..9i64 {
            let out = tick_beacon(&mut state, t, &get_block, 0, 10, 0, 100, 0);
            assert!(state.beam_sections.is_empty(), "pas encore commité t={t}");
            assert!(out.sounds.is_empty());
        }
        assert_eq!(state.last_check_y, 99, "90 blocs inspectés");
        let out = tick_beacon(&mut state, 9, &get_block, 0, 10, 0, 100, 0);
        assert_eq!(state.last_check_y, -1, "remis à min_y - 1 après commit");
        assert!(!state.beam_sections.is_empty());
        assert_eq!(state.beam_sections[0].height, 91);
        assert!(out.sounds.is_empty(), "levels encore 0");
        assert_eq!(state.effect_timer, 71);
        // Tick 80 (gameTime % 80 == 0) : pyramide calculée (1), effets + ambient.
        let out = tick_beacon(&mut state, 80, &get_block, 0, 10, 0, 100, 0);
        assert_eq!(state.levels, 1);
        assert!(out.apply_effects);
        assert_eq!(out.sounds, vec![BeaconSound::Ambient]);
        // Commit de la rescan (tick 80 : 10 blocs depuis min_y-1 → pas commit)
        // puis activation au commit suivant quand levels > 0 n'était pas actif?
        // `was_active` = levels avant ce tick (=1) : pas de nouvelle activation.
        // Test séparé d'activation : surface proche, commit + update même tick.
        let mut quick = BeaconState::default();
        let flat = move |x: i32, y: i32, z: i32| -> u16 {
            if x == 0 && z == 0 && y == 10 {
                beacon
            } else if y == 9 && (-1..=1).contains(&x) && (-1..=1).contains(&z) {
                iron
            } else {
                0
            }
        };
        let _ = &flat;
        // gameTime 0, surface 11 : balayage y=10..=11 (2 blocs) → commit.
        // Le faisceau était vide : pas d'`apply_effects` ni de pyramide à t=0.
        let out = tick_beacon(&mut quick, 0, &flat, 0, 10, 0, 11, 0);
        assert!(!out.apply_effects);
        assert!(out.sounds.is_empty());
        assert_eq!(quick.levels, 0);
        assert!(!quick.beam_sections.is_empty());
        // Ticks 1..79 : rien (pas de multiple de 80).
        for t in 1..80i64 {
            let out = tick_beacon(&mut quick, t, &flat, 0, 10, 0, 11, 0);
            assert!(out.sounds.is_empty(), "t={t}");
            assert!(!out.apply_effects);
        }
        // gameTime 80 : updateBase (1) + applyEffects/ambient, puis commit :
        // `was_active` = levels avant le tick (=0), flag1 = levels après (=1) :
        // activate + construct_beacon (même tick, cas Vanilla du faisceau court).
        let out = tick_beacon(&mut quick, 80, &flat, 0, 10, 0, 11, 0);
        assert!(out.apply_effects);
        assert_eq!(quick.levels, 1);
        assert_eq!(
            out.sounds,
            vec![BeaconSound::Ambient, BeaconSound::Activate]
        );
        assert_eq!(out.construct_beacon, Some(1));
        // Bloc opaque au-dessus : le faisceau est coupé au tick suivant.
        let stone = crate::world::block::default_state(id_by_name("stone").unwrap());
        let blocked = move |x: i32, y: i32, z: i32| -> u16 {
            if x == 0 && z == 0 && y == 10 {
                beacon
            } else if y == 11 {
                stone
            } else if y == 9 && (-1..=1).contains(&x) && (-1..=1).contains(&z) {
                iron
            } else {
                0
            }
        };
        let out = tick_beacon(&mut quick, 81, &blocked, 0, 10, 0, 12, 0);
        assert!(quick.beam_sections.is_empty());
        // Vanilla ne sonne `deactivate` que sur la transition de `levels` au
        // commit (`was_active`/`levels > 0`) : un faisceau coupé sans changement
        // de `levels` ne joue rien (le niveau n'est recalculé qu'aux 80 ticks
        // avec un faisceau déjà publié).
        assert_eq!(out.sounds, Vec::<BeaconSound>::new());
        // Pyramide détruite avec faisceau intact : à t=160, `updateBase` rend 0
        // et le commit du même tick joue `deactivate` (`levels 1 → 0`).
        let mut down = BeaconState::default();
        let no_pyramid = move |x: i32, y: i32, z: i32| -> u16 {
            if x == 0 && z == 0 && y == 10 {
                beacon
            } else {
                0
            }
        };
        let _ = tick_beacon(&mut down, 0, &flat, 0, 10, 0, 11, 0);
        let _ = tick_beacon(&mut down, 80, &flat, 0, 10, 0, 11, 0);
        assert_eq!(down.levels, 1);
        let out = tick_beacon(&mut down, 160, &no_pyramid, 0, 10, 0, 11, 0);
        assert_eq!(down.levels, 0);
        assert_eq!(out.sounds, vec![BeaconSound::Deactivate]);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 64 balises à faisceau haut
    /// (bord de verre jusqu'à y=300) sur 200 ticks — ancien balayage complet
    /// par tick (`beam_sections` + `update_base`) contre
    /// [`tick_beacon`] incrémental (10 blocs/tick, pyramide aux 80 ticks).
    /// `cargo test --bin minecraft_rs --profile test bench_beacon_scan_incremental -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_beacon_scan_incremental() {
        data();
        use crate::minecraft_data::id_by_name;
        let beacon = id_by_name("beacon").unwrap();
        let glass = id_by_name("red_stained_glass").unwrap();
        let get_block = |x: i32, y: i32, z: i32| -> u16 {
            if x == 0 && z == 0 && y == 10 {
                beacon
            } else if x == 0 && z == 0 && y > 10 && y <= 300 {
                glass
            } else {
                0
            }
        };
        let get_state = |x: i32, y: i32, z: i32| -> u16 {
            crate::world::block::default_state(get_block(x, y, z))
        };
        let n = 64usize;
        let ticks = 200i64;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let mut state = BeaconState::default();
                state.last_check_y = -1;
                for tick in 0..ticks {
                    let x = (i as i32) * 100;
                    if tick.rem_euclid(80) == 0 {
                        state.levels = update_base(
                            |bx, by, bz| {
                                let _ = (bx, bz);
                                if by == 9 && (bx - x).abs() <= 1 && bz.abs() <= 1 {
                                    crate::minecraft_data::id_by_name("iron_block").unwrap()
                                } else {
                                    0
                                }
                            },
                            x,
                            10,
                            0,
                            0,
                        );
                    }
                    state.beam_sections = beam_sections(
                        |bx, by, bz| {
                            if bx == x && bz == 0 {
                                get_block(0, by, 0)
                            } else {
                                0
                            }
                        },
                        x,
                        10,
                        0,
                        383,
                    );
                }
                std::hint::black_box(state.beam_sections.len());
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = std::time::Instant::now();
            for i in 0..n {
                let mut state = BeaconState::default();
                for tick in 0..ticks {
                    let x = (i as i32) * 100;
                    let res = tick_beacon(
                        &mut state,
                        tick,
                        &|bx, by, bz| {
                            if bx == x && bz == 0 {
                                get_state(0, by, 0)
                            } else {
                                0
                            }
                        },
                        x,
                        10,
                        0,
                        301,
                        0,
                    );
                    std::hint::black_box(&res);
                }
                std::hint::black_box(state.beam_sections.len());
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "balises {n}×{ticks} ticks : balayage complet {best_old:.3} ms → incrémental {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

}
