// command/types.rs — Types d'arguments Vanilla (Brigadier `ArgumentType`) :
//   - `word`, `string`, `integer`, `double`, `bool` ;
//   - `block_pos` (`x y z`, `~` relatif, `^` local) ;
//   - `item` / `block` (résolution via `minecraft_data`, autocomplétion) ;
//   - `gamemode`, `time` (unités `d`/`s`/`t`), `weather`, `entity`.
//
// Chaque type sait :
//   - `parse` : lire une valeur au curseur (messages Vanilla exacts) ;
//   - `suggestions` : proposer des complétions pour le Tab (préfixe partiel).
use super::dispatcher::CommandSyntaxException;
use super::parser::{Coordinates, StringReader};

/// Résout une clé de traduction (repli en dur, identique à `en_us.json`).
fn msg(key: &str, fallback: &'static str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// Message formaté (`%s` séquentiels).
fn fmt(key: &str, fallback: &'static str, args: &[&str]) -> String {
    let mut out = msg(key, fallback);
    for (index, arg) in args.iter().enumerate() {
        out = out.replace(&format!("%{}$s", index + 1), arg);
    }
    for a in args {
        out = out.replacen("%s", a, 1);
    }
    out
}

/// Contexte d'autocomplétion (nom/position du joueur pour `entity`/`pos`).
#[derive(Clone, Debug)]
pub struct SuggestionCtx {
    pub player_name: String,
    pub player_pos: [f64; 3],
    /// Tags NBT du joueur (`/tag … remove`).
    pub player_tags: Vec<String>,
    /// Objectifs scoreboard (`ObjectiveArgument`).
    pub objectives: Vec<String>,
    /// Identifiants des barres de boss personnalisées (`SUGGEST_BOSS_BAR` des
    /// commandes `/bossbar` et `/execute store … bossbar`).
    pub bossbars: Vec<String>,
    /// Identifiants des data packs sélectionnés (`DataPacks.Enabled` :
    /// `vanilla`, `bundle`, `file/<nom>`) pour `/datapack disable|after|before`.
    pub datapacks_enabled: Vec<String>,
    /// Identifiants des data packs disponibles dans `<monde>/datapacks/`
    /// (`file/<nom>`, non sélectionnés) pour `/datapack enable <nom>`.
    pub datapacks_available: Vec<String>,
}

impl Default for SuggestionCtx {
    fn default() -> Self {
        Self {
            player_name: "Player".to_string(),
            player_pos: [0.0, 0.0, 0.0],
            player_tags: Vec::new(),
            objectives: Vec::new(),
            bossbars: Vec::new(),
            datapacks_enabled: Vec::new(),
            datapacks_available: Vec::new(),
        }
    }
}

/// Mode de jeu (GameType 1.20.1 : 0 survie, 1 créatif, 2 aventure, 3
/// spectateur) — l'enum et ses helpers vivent dans `gamerules.rs` (source de
/// vérité partagée par le gameplay : casse/pose/interaction/collision/vol).
pub use crate::gamerules::GameMode;

/// Météo du monde (champ `App::weather` : 0 clair, 1 pluie, 2 orage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}

impl Weather {
    pub fn id(self) -> u8 {
        match self {
            Weather::Clear => 0,
            Weather::Rain => 1,
            Weather::Thunder => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Weather::Clear => "clear",
            Weather::Rain => "rain",
            Weather::Thunder => "thunder",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "clear" => Some(Weather::Clear),
            "rain" => Some(Weather::Rain),
            "thunder" => Some(Weather::Thunder),
            _ => None,
        }
    }

    pub fn all() -> [&'static str; 3] {
        ["clear", "rain", "thunder"]
    }
}

/// Particule de `/particle` (`ParticleArgument` : identifiant nu ou suivi de
/// l'option du type, ex. `block minecraft:stone`, `dust 1 0 0 1`,
/// `dust_color_transition 1 0 0 1 0 0 1`, `item minecraft:apple`).
#[derive(Clone, Debug, PartialEq)]
pub enum ParticleArg {
    /// Particule sans option (`minecraft:flame`…).
    Simple(String),
    /// `BlockParticleOption` (`block`, `block_marker`, `falling_dust`) : bloc
    /// résolu depuis `block_state` (propriétés validées, NBT accepté/ignoré
    /// comme l'état seul de la particule).
    Block { name: String, block_id: u16 },
    /// `DustParticleOptions` : `r g b scale` (`scale` borné `0,01..4`).
    Dust { name: String, rgb: u32, scale: f32 },
    /// `DustColorTransitionOptions` : `r g b scale r2 g2 b2`.
    DustColorTransition {
        name: String,
        from: u32,
        to: u32,
        scale: f32,
    },
    /// `ItemParticleOption` : pile d'item (seul l'id moteur est conservé).
    Item { name: String, item_id: u16 },
}

impl ParticleArg {
    /// Nom complet `namespace:path` de la particule.
    pub fn name(&self) -> &str {
        match self {
            ParticleArg::Simple(n)
            | ParticleArg::Block { name: n, .. }
            | ParticleArg::Dust { name: n, .. }
            | ParticleArg::DustColorTransition { name: n, .. }
            | ParticleArg::Item { name: n, .. } => n,
        }
    }
}

/// Valeur d'argument produite par un type.
#[derive(Clone, Debug, PartialEq)]
pub enum ArgValue {
    Word(String),
    Str(String),
    Int(i32),
    Double(f64),
    Bool(bool),
    /// Position (vec3) : doubles, `~`/`^` résolus à l'exécution.
    Pos(Coordinates),
    /// Position de bloc : entiers, `~`/`^` résolus à l'exécution.
    BlockPos(Coordinates),
    /// Nom d'item normalisé (sans `minecraft:`), résolu dans `items.json`.
    Item(String),
    /// Entrée de bloc (`BlockStateArgument`) : bloc + propriétés définies +
    /// NBT optionnel (`BlockInput`).
    Block(crate::command::block_predicate::BlockInput),
    /// Prédicat de bloc (`BlockPredicateArgument`) : bloc ou tag, propriétés,
    /// NBT optionnel (`BlockPredicate`).
    BlockPredicate(crate::command::block_predicate::BlockPredicate),
    GameMode(GameMode),
    /// Durée en ticks (`TimeArgument`).
    Time(i32),
    Weather(Weather),
    /// Entité (nom de joueur ou `@p`/`@s`/`@a`).
    Entity(String),
    /// Rotation `yaw pitch` (`Vec2Argument.vec2(false)`).
    Rotation(crate::command::parser::Coord, crate::command::parser::Coord),
    /// Plage d'entiers (`RangeArgument.intRange()`, `/execute if score … matches`).
    IntRange(crate::command::parser::IntRange),
    /// Particule (`ParticleArgument` : nom + option du type).
    Particle(ParticleArg),
    /// Angle (`AngleArgument`) : absolu ou relatif (`~`).
    Angle(crate::command::parser::Coord),
}

/// Types d'arguments disponibles dans l'arbre de commandes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArgumentType {
    Word,
    String,
    /// `ResourceLocationArgument.id()` : `namespace:chemin` (namespace par
    /// défaut `minecraft`), validé par `ResourceLocation::parse`.
    ResourceLocation,
    /// `DimensionArgument.dimension()` de `/execute in` : identifiant de
    /// dimension (`minecraft:overworld`, `minecraft:the_nether`,
    /// `minecraft:the_end`, ou clé custom), résolu à l'exécution.
    Dimension,
    /// `ScoreHolderArgument` : `@p`/`@s`/`@a`/`@r`/`*` ou nom de joueur.
    ScoreHolder,
    Integer {
        min: Option<i32>,
        max: Option<i32>,
    },
    Double {
        min: Option<f64>,
        max: Option<f64>,
    },
    /// `FloatArgumentType` (`/worldborder damage …`).
    Float {
        min: Option<f32>,
        max: Option<f32>,
    },
    Bool,
    /// `Vec3Argument.vec3()` : `x y z`, entiers centrés, `~`/`^`.
    Pos,
    /// `BlockPosArgument.blockPos()` : `x y z` entiers, `~`/`^`.
    BlockPos,
    /// `Vec2Argument.vec2()` : `x z` (entiers centrés), `~` relatif.
    Vec2,
    Item,
    /// `BlockStateArgument.block()` : `<bloc>[<états>]{<nbt>}` (`BlockInput`).
    Block,
    /// `BlockPredicateArgument.blockPredicate()` : `<bloc>[<états>]{<nbt>}` ou
    /// `#<tag>[<états>]{<nbt>}` (`BlockPredicate`).
    BlockPredicate,
    GameMode,
    /// `TimeArgument` : `0`, `5t`, `2s`, `1d` (minimum optionnel en ticks).
    Time {
        min: Option<i32>,
    },
    Weather,
    /// `EntityArgument.players()` : nom de joueur (ou sélecteur simple).
    Entity,
    /// Variante restreinte de `/summon` : seules les entités existantes du
    /// moteur sont acceptées (aujourd'hui `item`, cf. `ItemEntity`).
    EntitySummon,
    /// `ResourceOrTagKeyArgument` de `/locate structure` (`Registries.STRUCTURE`).
    Structure,
    /// `ResourceOrTagArgument` de `/locate biome` (`Registries.BIOME`).
    Biome,
    /// `ResourceArgument` de `/effect` (`Registries.MOB_EFFECT`).
    MobEffect,
    /// `ResourceOrTagArgument` de `/locate poi` (`Registries.POINT_OF_INTEREST_TYPE`).
    Poi,
    /// `Vec2Argument.vec2(false)` de `/tp ... <rotation>`.
    Rotation,
    /// `ResourceArgument.resource(Registries.ENCHANTMENT)` de `/enchant`.
    Enchantment,
    /// `ResourceLocationArgument.id()` de `/playsound` (suggestion fournie par
    /// `SuggestionProviders.AVAILABLE_SOUNDS`, cf. `assets/minecraft/sounds.json`).
    Sound,
    /// `ComponentArgument.textComponent()` de `/title` : composant texte JSON
    /// (objet `{"text":…}`, chaîne littérale, tableau…), stocké brut et converti
    /// à l'exécution par `components::from_json`.
    Component,
    /// `SwizzleArgument.swizzle()` de `/execute align` : combinaison de `x`,
    /// `y`, `z` sans doublon (`xz`, `x`, `xyz`…).
    Swizzle,
    /// `EntityAnchorArgument.anchor()` de `/execute anchored|facing entity` :
    /// `feet` ou `eyes`.
    Anchor,
    /// `HeightmapTypeArgument.heightmap()` de `/execute positioned over` :
    /// types conservés après worldgen (`Heightmap.Types.keepAfterWorldgen`).
    Heightmap,
    /// `RangeArgument.intRange()` de `/execute if score … matches`.
    IntRange,
    /// `ParticleArgument.particle()` de `/particle` : identifiant du registre
    /// `BuiltInRegistries.PARTICLE_TYPE` (1.20.1).
    Particle,
    /// `NbtPathArgument.nbtPath()` de `/data` et `/execute if data`.
    NbtPath,
    /// `CompoundTagArgument.compoundTag()` de `/summon … <nbt>` : texte SNBT
    /// d'un compound `{…}` (stocké brut, analysé par `parse_snbt_compound`).
    NbtCompound,
    /// `StringArgumentType.word()` de `/tag … add|remove <nom>` (suggestions
    /// restreintes aux tags de la cible).
    TagName,
    /// `ObjectiveArgument.objective()` : nom d'objectif scoreboard.
    Objective,
    /// `ResourceLocationArgument.id()` de `/advancement` : identifiant
    /// quelconque ; la résolution dans le registre se fait à l'exécution
    /// (`AdvancementCommands`, `advancement.advancementNotFound`).
    Advancement,
    /// `ResourceLocationArgument.id()` de `/loot` : identifiant de table de
    /// butin (suggestions `SUGGEST_LOOT_TABLE`, aucune validation au parse).
    LootTable,
    /// `ResourceLocationArgument.id()` de `/place template` : nom du modèle
    /// NBT (`worldgen/structures/<nom>.nbt`).
    Template,
    /// `ResourceKeyArgument.key(Registries.CONFIGURED_FEATURE)` de
    /// `/place feature` : identifiant de feature configurée.
    Feature,
    /// `ResourceKeyArgument.key(Registries.TEMPLATE_POOL)` de
    /// `/place jigsaw` : identifiant de pool de modèles.
    TemplatePool,
    /// `StringArgumentType.greedyString()` : le reste de la ligne.
    GreedyString,
    /// `ColumnPosArgument.columnPos()` : `x z` (coordonnées de bloc).
    ColumnPos,
    /// `AngleArgument.angle()` : `0`, `~`, `~-5` (relatif à la rotation de la
    /// source).
    Angle,
    /// `TemplateRotationArgument.templateRotation()`.
    TemplateRotation,
    /// `TemplateMirrorArgument.templateMirror()`.
    TemplateMirror,
    /// `SlotArgument.slot()` des commandes `/item` : nom de slot Vanilla
    /// (`weapon.mainhand`, `armor.head`, `inventory.N`, `container.N`, …)
    /// résolu en index numérique (`ArgValue::Int`).
    Slot,
    /// `ResourceArgument.resource(Registries.DAMAGE_TYPE)` de `/damage` :
    /// identifiant de type de dégâts du registre 1.20.1 (`minecraft:generic`,
    /// `in_fire`, `out_of_world`, …), validé au parse.
    DamageType,
    /// `FunctionArgument.functions()` : fonction (`ns:chemin`) ou tag de
    /// fonctions (`#ns:tag`), normalisé (namespace `minecraft` par défaut).
    Function,
    /// `ResourceArgument.resource(Registries.ATTRIBUTE)` de `/attribute` :
    /// identifiant d'attribut du registre 1.20.1 (`minecraft:generic.*`,
    /// `minecraft:zombie.spawn_reinforcements`, `minecraft:horse.jump_strength`).
    Attribute,
    /// `UuidArgument.uuid()` de `/attribute` : UUID `8-4-4-4-12` (groupes plus
    /// courts acceptés comme `UUID.fromString`), stocké en texte normalisé.
    Uuid,
}

/// Heightmaps acceptés par `HeightmapTypeArgument` (`Heightmap.Types`
/// conservés après worldgen, `Heightmap.java`), en minuscules.
pub const HEIGHTMAP_TYPES: &[&str] = &[
    "world_surface",
    "ocean_floor",
    "motion_blocking",
    "motion_blocking_no_leaves",
];

/// `SlotArgument.SLOTS` (1.20.1) : noms de slots → index numérique interne.
///
/// Les valeurs reproduisent exactement `SlotArgument.java` (`container.0..53`,
/// `hotbar.0..8`, `inventory.0..26` (9 + k), `enderchest.0..26` (200 + k),
/// `villager.0..7` (300 + k), `horse.0..14` (500 + k), `weapon`/`weapon.mainhand`
/// 98, `weapon.offhand` 99, `armor.head` 103, `armor.chest` 102,
/// `armor.legs` 101, `armor.feet` 100, `horse.saddle` 400,
/// `horse.armor` 401, `horse.chest` 499).
pub fn slot_from_name(raw: &str) -> Option<i32> {
    if let Some(index) = raw.strip_prefix("container.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..54).contains(i)) {
            return Some(i);
        }
    }
    if let Some(index) = raw.strip_prefix("hotbar.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..9).contains(i)) {
            return Some(i);
        }
    }
    if let Some(index) = raw.strip_prefix("inventory.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..27).contains(i)) {
            return Some(9 + i);
        }
    }
    if let Some(index) = raw.strip_prefix("enderchest.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..27).contains(i)) {
            return Some(200 + i);
        }
    }
    if let Some(index) = raw.strip_prefix("villager.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..8).contains(i)) {
            return Some(300 + i);
        }
    }
    if let Some(index) = raw.strip_prefix("horse.") {
        if let Some(i) = index.parse::<i32>().ok().filter(|i| (0..15).contains(i)) {
            return Some(500 + i);
        }
    }
    match raw {
        "weapon" | "weapon.mainhand" => Some(98),
        "weapon.offhand" => Some(99),
        "armor.head" => Some(103),
        "armor.chest" => Some(102),
        "armor.legs" => Some(101),
        "armor.feet" => Some(100),
        "horse.saddle" => Some(400),
        "horse.armor" => Some(401),
        "horse.chest" => Some(499),
        _ => None,
    }
}

/// Noms de slots suggérés par `SlotArgument.listSuggestions` (même ordre
/// logique que `SlotArgument.SLOTS`, sans doublon).
pub fn slot_names() -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..54 {
        out.push(format!("container.{i}"));
    }
    for i in 0..9 {
        out.push(format!("hotbar.{i}"));
    }
    for i in 0..27 {
        out.push(format!("inventory.{i}"));
    }
    for i in 0..27 {
        out.push(format!("enderchest.{i}"));
    }
    for i in 0..8 {
        out.push(format!("villager.{i}"));
    }
    for i in 0..15 {
        out.push(format!("horse.{i}"));
    }
    for name in [
        "weapon",
        "weapon.mainhand",
        "weapon.offhand",
        "armor.head",
        "armor.chest",
        "armor.legs",
        "armor.feet",
        "horse.saddle",
        "horse.armor",
        "horse.chest",
    ] {
        out.push(name.to_string());
    }
    out
}

/// Types de dégâts du registre Vanilla 1.20.1 (`DamageTypes.java`), sans
/// namespace `minecraft:`.
pub const DAMAGE_TYPE_NAMES: &[&str] = &[
    "in_fire",
    "lightning_bolt",
    "on_fire",
    "lava",
    "hot_floor",
    "in_wall",
    "cramming",
    "drown",
    "starve",
    "cactus",
    "fall",
    "fly_into_wall",
    "out_of_world",
    "generic",
    "magic",
    "wither",
    "dragon_breath",
    "dry_out",
    "sweet_berry_bush",
    "freeze",
    "stalagmite",
    "falling_block",
    "falling_anvil",
    "falling_stalactite",
    "sting",
    "mob_attack",
    "mob_attack_no_aggro",
    "player_attack",
    "arrow",
    "trident",
    "mob_projectile",
    "fireworks",
    "fireball",
    "unattributed_fireball",
    "wither_skull",
    "thrown",
    "indirect_magic",
    "thorns",
    "explosion",
    "player_explosion",
    "sonic_boom",
    "bad_respawn_point",
    "outside_border",
    "generic_kill",
];

/// `ResourceArgument.resource(Registries.DAMAGE_TYPE)` : normalise et valide un
/// identifiant de type de dégâts (`None` si hors registre).
pub fn parse_damage_type(raw: &str) -> Option<String> {
    let (namespace, path) = raw.split_once(':').unwrap_or(("minecraft", raw));
    if namespace != "minecraft" || !DAMAGE_TYPE_NAMES.contains(&path) {
        return None;
    }
    Some(format!("minecraft:{path}"))
}

/// Particules du registre 1.20.1 (`BuiltInRegistries.PARTICLE_TYPE`, cf.
/// `ParticleTypes.java`), triées alphabétiquement comme le registre.
pub const PARTICLE_NAMES: &[&str] = &[
    "ambient_entity_effect",
    "angry_villager",
    "ash",
    "block",
    "block_marker",
    "bubble",
    "bubble_column_up",
    "bubble_pop",
    "campfire_cosy_smoke",
    "campfire_signal_smoke",
    "cherry_leaves",
    "cloud",
    "composter",
    "crit",
    "crimson_spore",
    "current_down",
    "damage_indicator",
    "dolphin",
    "dragon_breath",
    "dripping_dripstone_lava",
    "dripping_dripstone_water",
    "dripping_honey",
    "dripping_lava",
    "dripping_obsidian_tear",
    "dripping_water",
    "dust",
    "dust_color_transition",
    "effect",
    "egg_crack",
    "elder_guardian",
    "electric_spark",
    "enchant",
    "enchanted_hit",
    "end_rod",
    "entity_effect",
    "explosion",
    "explosion_emitter",
    "falling_dripstone_lava",
    "falling_dripstone_water",
    "falling_dust",
    "falling_honey",
    "falling_lava",
    "falling_nectar",
    "falling_obsidian_tear",
    "falling_spore_blossom",
    "falling_water",
    "firework",
    "fishing",
    "flame",
    "flash",
    "glow",
    "glow_squid_ink",
    "happy_villager",
    "heart",
    "instant_effect",
    "item",
    "item_slime",
    "item_snowball",
    "landing_honey",
    "landing_lava",
    "landing_obsidian_tear",
    "large_smoke",
    "lava",
    "mycelium",
    "nautilus",
    "note",
    "poof",
    "portal",
    "rain",
    "reverse_portal",
    "scrape",
    "sculk_charge",
    "sculk_charge_pop",
    "sculk_soul",
    "shriek",
    "small_flame",
    "smoke",
    "sneeze",
    "snowflake",
    "sonic_boom",
    "soul",
    "soul_fire_flame",
    "spit",
    "splash",
    "spore_blossom_air",
    "squid_ink",
    "sweep_attack",
    "totem_of_undying",
    "underwater",
    "vibration",
    "warped_spore",
    "wax_off",
    "wax_on",
    "white_ash",
    "witch",
];

/// Résout `minecraft:<nom>` dans le registre des particules.
pub fn particle(name: &str) -> Option<&'static str> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    PARTICLE_NAMES.iter().find(|n| **n == short).copied()
}

/// Float d'option de particule (`StringReader.readFloat` précédé de
/// `expect(' ')` dans les désérialiseurs Java).
fn particle_option_float(reader: &mut StringReader) -> Result<f32, CommandSyntaxException> {
    reader.skip_whitespace();
    if !reader.can_read() {
        return Err(reader.error("Expected float"));
    }
    reader.read_float()
}

/// Convertit trois composantes couleur `0..1` (floats de commande, comme
/// `Vec3.fromRGB24`/`DustParticleOptions`) en RGB 8 bits.
fn particle_rgb(r: f32, g: f32, b: f32) -> u32 {
    let q = |v: f32| ((v.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    (q(r) << 16) | (q(g) << 8) | q(b)
}

fn particle_names() -> Vec<String> {
    PARTICLE_NAMES
        .iter()
        .map(|name| format!("minecraft:{}", name))
        .collect()
}

/// Effets de statut 1.20.1 (`BuiltInRegistries.MOB_EFFECT`), avec leur
/// indicateur `MobEffect.isInstantenous()`. L'ordre est alphabétique, comme le
/// registre Vanilla.
pub const MOB_EFFECTS: &[(&str, bool)] = &[
    ("absorption", false),
    ("bad_omen", false),
    ("blindness", false),
    ("conduit_power", false),
    ("darkness", false),
    ("dolphins_grace", false),
    ("fire_resistance", false),
    ("glowing", false),
    ("haste", false),
    ("health_boost", false),
    ("hero_of_the_village", false),
    ("hunger", false),
    ("instant_damage", true),
    ("instant_health", true),
    ("invisibility", false),
    ("jump_boost", false),
    ("levitation", false),
    ("luck", false),
    ("mining_fatigue", false),
    ("nausea", false),
    ("night_vision", false),
    ("poison", false),
    ("regeneration", false),
    ("resistance", false),
    ("saturation", true),
    ("slow_falling", false),
    ("slowness", false),
    ("speed", false),
    ("strength", false),
    ("unluck", false),
    ("water_breathing", false),
    ("weakness", false),
    ("wither", false),
];

/// `MobEffect` par nom court (`minecraft:speed` → `speed`).
pub fn mob_effect(name: &str) -> Option<(&'static str, bool)> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    MOB_EFFECTS
        .iter()
        .find(|(id, _)| *id == short)
        .copied()
}

fn mob_effect_names() -> Vec<String> {
    MOB_EFFECTS
        .iter()
        .map(|(name, _)| format!("minecraft:{}", name))
        .collect()
}

/// Identifiants du registre des enchantements (`minecraft:<nom>`), triés.
fn enchantment_names() -> Vec<String> {
    let mut out: Vec<String> = crate::minecraft_data::all_enchantments()
        .iter()
        .map(|e| format!("minecraft:{}", e.name))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Identifiants de `sounds.json` (`minecraft:<nom>`), triés — équivalent de
/// `SuggestionProviders.AVAILABLE_SOUNDS` côté client.
fn sound_names() -> Vec<String> {
    crate::audio::sound_names()
        .iter()
        .map(|n| format!("minecraft:{}", n))
        .collect()
}

/// Identifiants de structures du registre (`minecraft:<nom>`), lus depuis les
/// fichiers `worldgen/structure/*.json` (ordre alphabétique du registre).
fn structure_names() -> Vec<String> {
    let dir = std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT).join("structure");
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "json").unwrap_or(false) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    out.push(format!("minecraft:{}", stem));
                }
            }
        }
    }
    if out.is_empty() {
        // Repli (données worldgen absentes) : structures portées les plus
        // courantes, pour que le Tab reste utile hors worldgen.
        for name in [
            "buried_treasure",
            "desert_pyramid",
            "end_city",
            "igloo",
            "jungle_temple",
            "mansion",
            "mineshaft",
            "monument",
            "fortress",
            "ocean_ruin",
            "ruined_portal",
            "shipwreck",
            "stronghold",
            "swamp_hut",
            "village_plains",
        ] {
            out.push(format!("minecraft:{}", name));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Scanne un dossier de données (`worldgen/<sous-dossier>` ou
/// `worldgen/structures`) et retourne les identifiants `minecraft:<chemin>`
/// des fichiers portant l'extension `ext`. Les chemins de sous-dossiers sont
/// conservés (`village/plains/houses/...`), comme les registres Vanilla.
fn data_names(root: &std::path::Path, subdir: &str, ext: &str) -> Vec<String> {
    let dir = root.join(subdir);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Récursion locale (une seule profondeur utile, mais les pools et
            // modèles sont arborescents).
            for nested in walk_data(&path) {
                if let Some(stem) = relative_stem(&dir, &nested, ext) {
                    out.push(format!("minecraft:{}", stem));
                }
            }
        } else if let Some(stem) = relative_stem(&dir, &path, ext) {
            out.push(format!("minecraft:{}", stem));
        }
    }
    out.sort();
    out.dedup();
    out
}

fn walk_data(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk_data(&path));
        } else {
            out.push(path);
        }
    }
    out
}

fn relative_stem(root: &std::path::Path, path: &std::path::Path, ext: &str) -> Option<String> {
    if !path.extension().map(|e| e == ext).unwrap_or(false) {
        return None;
    }
    let rel = path.strip_prefix(root).ok()?;
    Some(rel.with_extension("").to_string_lossy().replace('\\', "/"))
}

fn feature_names() -> Vec<String> {
    data_names(
        std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT),
        "configured_feature",
        "json",
    )
}

fn template_pool_names() -> Vec<String> {
    data_names(
        std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT),
        "template_pool",
        "json",
    )
}

fn template_names() -> Vec<String> {
    // Les modèles NBT vivent dans `worldgen/structures`, un niveau au-dessus
    // de `DEFAULT_DATA_ROOT` (`worldgen/worldgen`).
    let root = std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT);
    data_names(root.parent().unwrap_or(root), "structures", "nbt")
}

/// Identifiants de biomes du registre global (`minecraft:<nom>`).
fn biome_names() -> Vec<String> {
    let mut out = match crate::world::gen::biome::biome_registry() {
        Ok(registry) => registry.iter().map(|b| b.key.to_string()).collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

/// Tags de biomes (`#minecraft:is_overworld`, …), lus depuis
/// `worldgen/tags/worldgen/biome/*.json` (noms seuls, sans résolution).
fn biome_tag_names() -> Vec<String> {
    let dir = std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT)
        .parent()
        .map(|p| p.join("tags").join("worldgen").join("biome"))
        .unwrap_or_default();
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "json").unwrap_or(false) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    out.push(format!("#minecraft:{}", stem));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Suggestion `ResourceOrTag`: éléments + tags `#minecraft:…` quand le
/// préfixe commence par `#` (comme `ElementSuggestionType.ALL`).
fn suggest_resource_or_tag(elements: &[String], tags: &[String], partial: &str) -> Vec<String> {
    if let Some(tag_partial) = partial.strip_prefix('#') {
        let mut out: Vec<String> = tags
            .iter()
            .filter(|full| matches_substr(tag_partial, full.trim_start_matches('#')))
            .cloned()
            .collect();
        out.sort();
        return out;
    }
    suggest_resources(elements, partial)
}

/// Nombre maximal d'identifiants d'items parcourus pour l'autocomplétion.
const ITEM_SCAN_MAX: u32 = 4096;

/// Noms d'items pour l'autocomplétion (`minecraft:<nom>`, triés).
///
/// Construits à la demande : `minecraft_data` peut être chargé après le
/// premier appel (pas de cache `OnceLock` empoisonnable).
fn item_names() -> Vec<String> {
    let mut out = Vec::new();
    for id in 0..ITEM_SCAN_MAX {
        if let Some(name) = crate::minecraft_data::item_name_by_id(id) {
            out.push(format!("minecraft:{}", name));
        }
    }
    out.sort();
    out
}

/// Noms de blocs pour l'autocomplétion (`minecraft:<nom>`, triés).
fn block_names() -> Vec<String> {
    let mut out = Vec::new();
    for id in 0..crate::minecraft_data::block_count() {
        let name = crate::minecraft_data::block_name(id as u16);
        if name != "unknown" {
            out.push(format!("minecraft:{}", name));
        }
    }
    out.sort();
    out
}

/// Tags de blocs pour `BlockPredicateArgument` (`#minecraft:logs`, …) : les
/// tags du registre dont les entrées sont des blocs.
fn block_tag_names_prefixed() -> Vec<String> {
    super::dispatcher::block_tag_names()
        .into_iter()
        .map(|name| {
            if name.contains(':') {
                format!("#{}", name)
            } else {
                format!("#minecraft:{}", name)
            }
        })
        .collect()
}

/// `SharedSuggestionProvider.matchesSubStr` : le candidat commence par le
/// préfixe à un début de segment `_` près (`oak` matche `stripped_oak_log`).
pub fn matches_substr(partial: &str, candidate: &str) -> bool {
    let partial = partial.to_ascii_lowercase();
    let candidate = candidate.to_ascii_lowercase();
    if partial.is_empty() {
        return true;
    }
    let mut start = 0usize;
    loop {
        if candidate[start..].starts_with(&partial) {
            return true;
        }
        match candidate[start..].find('_') {
            Some(pos) => {
                start += pos + 1;
                if start >= candidate.len() {
                    return false;
                }
            }
            None => return false,
        }
    }
}

/// Normalise un identifiant de ressource (`minecraft:stone` → `stone`).
/// Un namespace inconnu est conservé tel quel (la résolution échouera avec
/// « Unknown item/block … », comme Vanilla) ; `None` = identifiant invalide.
fn normalize_resource(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    match raw.split_once(':') {
        Some((ns, path)) if !path.is_empty() => {
            if ns == "minecraft" {
                Some(path.to_string())
            } else {
                Some(raw.to_string())
            }
        }
        Some(_) => None,
        None => Some(raw.to_string()),
    }
}

/// Suggestion « ressource » façon `filterResources` : les noms complets
/// (`minecraft:…`) sont proposés, le filtrage gère le namespace implicite.
fn suggest_resources(names: &[String], partial: &str) -> Vec<String> {
    let has_namespace = partial.contains(':');
    names
        .iter()
        .filter(|full| {
            if has_namespace {
                matches_substr(partial, full)
            } else {
                let path = full.strip_prefix("minecraft:").unwrap_or(full);
                matches_substr(partial, path)
            }
        })
        .cloned()
        .collect()
}

fn suggest_literals(values: &[&str], partial: &str) -> Vec<String> {
    let p = partial.to_ascii_lowercase();
    values
        .iter()
        .filter(|v| v.to_ascii_lowercase().starts_with(&p))
        .map(|v| v.to_string())
        .collect()
}

/// Suggestions `SharedSuggestionProvider.suggestCoordinates`.
fn suggest_coordinates(partial: &str, pos: [f64; 3]) -> Vec<String> {
    if partial.starts_with('^') {
        let candidate = "^ ^ ^";
        return if candidate.starts_with(partial) {
            vec![candidate.to_string()]
        } else {
            Vec::new()
        };
    }
    let x = pos[0].floor() as i64;
    let y = pos[1].floor() as i64;
    let z = pos[2].floor() as i64;
    let candidates = [
        format!("{}", x),
        format!("{} {}", x, y),
        format!("{} {} {}", x, y, z),
    ];
    candidates
        .iter()
        .filter(|c| c.starts_with(partial))
        .cloned()
        .collect()
}

/// Lit le texte brut d'un argument `NbtPath` au curseur : les espaces ne
/// séparent l'argument que hors guillemets, compounds `{…}` et crochets `[…]`
/// (comme `NbtPathArgument.parse`, qui consomme les clés quotées et les motifs
/// SNBT avant de s'arrêter sur l'espace séparateur Brigadier).
/// Lit un compound SNBT `{…}` équilibré (guillemets et échappements
/// respectés), jusqu'à l'accolade fermante correspondante. `None` si le
/// curseur ne pointe pas sur `{`.
fn read_nbt_compound_raw(reader: &mut StringReader) -> Option<String> {
    reader.skip_whitespace();
    if reader.peek() != Some('{') {
        return None;
    }
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut braces = 0i32;
    let mut brackets = 0i32;
    while let Some(c) = reader.peek() {
        if let Some(q) = quote {
            out.push(c);
            reader.skip();
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push(c);
                reader.skip();
            }
            '{' => {
                braces += 1;
                out.push(c);
                reader.skip();
            }
            '}' => {
                braces -= 1;
                out.push(c);
                reader.skip();
                if braces == 0 && brackets == 0 {
                    return Some(out);
                }
            }
            '[' => {
                brackets += 1;
                out.push(c);
                reader.skip();
            }
            ']' => {
                brackets -= 1;
                out.push(c);
                reader.skip();
            }
            _ => {
                out.push(c);
                reader.skip();
            }
        }
    }
    Some(out)
}

fn read_nbt_path_raw(reader: &mut StringReader) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut braces = 0i32;
    let mut brackets = 0i32;
    while let Some(c) = reader.peek() {
        if let Some(q) = quote {
            out.push(c);
            reader.skip();
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push(c);
                reader.skip();
            }
            '{' => {
                braces += 1;
                out.push(c);
                reader.skip();
            }
            '}' => {
                braces -= 1;
                out.push(c);
                reader.skip();
            }
            '[' => {
                brackets += 1;
                out.push(c);
                reader.skip();
            }
            ']' => {
                brackets -= 1;
                out.push(c);
                reader.skip();
            }
            ' ' if braces <= 0 && brackets <= 0 => break,
            _ => {
                out.push(c);
                reader.skip();
            }
        }
    }
    out
}

impl ArgumentType {
    /// `ArgumentType.parse` : lit une valeur au curseur.
    pub fn parse(&self, reader: &mut StringReader) -> Result<ArgValue, CommandSyntaxException> {
        match *self {
            ArgumentType::Word => Ok(ArgValue::Word(reader.read_unquoted_string())),
            ArgumentType::String => Ok(ArgValue::Str(reader.read_string()?)),
            ArgumentType::ResourceLocation => {
                let location = reader.read_resource_location_checked()?;
                Ok(ArgValue::Str(format!(
                    "{}:{}",
                    location.namespace, location.path
                )))
            }
            ArgumentType::Dimension => {
                // `DimensionArgument.parse` = `ResourceLocation.read` : la
                // validité de la dimension (registre) est vérifiée à
                // l'exécution (`DimensionArgument.getDimension`).
                let location = reader.read_resource_location_checked()?;
                Ok(ArgValue::Str(format!(
                    "{}:{}",
                    location.namespace, location.path
                )))
            }
            ArgumentType::ScoreHolder => {
                let raw = reader.read_until_space();
                if raw.is_empty() {
                    return Err(reader.error("Expected score holder"));
                }
                Ok(ArgValue::Entity(raw))
            }
            ArgumentType::Integer { min, max } => {
                let v = reader.read_int()?;
                if let Some(min) = min {
                    if v < min {
                        return Err(reader.error(format!(
                            "Integer must not be less than {}, found {}",
                            min, v
                        )));
                    }
                }
                if let Some(max) = max {
                    if v > max {
                        return Err(reader.error(format!(
                            "Integer must not be greater than {}, found {}",
                            max, v
                        )));
                    }
                }
                Ok(ArgValue::Int(v))
            }
            ArgumentType::Double { min, max } => {
                let v = reader.read_double()?;
                if let Some(min) = min {
                    if v < min {
                        return Err(reader
                            .error(format!("Double must not be less than {}, found {}", min, v)));
                    }
                }
                if let Some(max) = max {
                    if v > max {
                        return Err(reader
                            .error(format!("Double must not be more than {}, found {}", max, v)));
                    }
                }
                Ok(ArgValue::Double(v))
            }
            ArgumentType::Float { min, max } => {
                // `FloatArgumentType.parse` : bornes `argument.float.low`/`.big`.
                let v = reader.read_float_bounded(min, max)?;
                Ok(ArgValue::Double(v as f64))
            }
            ArgumentType::Bool => Ok(ArgValue::Bool(reader.read_bool()?)),
            ArgumentType::Pos => Ok(ArgValue::Pos(reader.read_vec3()?)),
            ArgumentType::Rotation => {
                let (yaw, pitch) = reader.read_rotation()?;
                Ok(ArgValue::Rotation(yaw, pitch))
            }
            ArgumentType::BlockPos => Ok(ArgValue::BlockPos(reader.read_block_pos()?)),
            ArgumentType::Vec2 => Ok(ArgValue::Pos(reader.read_vec2()?)),
            ArgumentType::Item => {
                let raw = reader.read_resource_location();
                let Some(name) = normalize_resource(&raw) else {
                    return Err(reader.error("Invalid ID"));
                };
                let known = crate::minecraft_data::item_id_by_name(&name).is_some()
                    || crate::minecraft_data::id_by_name(&name).is_some();
                if !known {
                    return Err(reader.error(format!("Unknown item '{}'", raw)));
                }
                Ok(ArgValue::Item(name))
            }
            ArgumentType::Block => {
                // `BlockStateArgument` : `BlockStateParser.parseForBlock(..., true)`.
                let input = super::block_predicate::parse_block_input(reader)?;
                Ok(ArgValue::Block(input))
            }
            ArgumentType::BlockPredicate => {
                // `BlockPredicateArgument` : `BlockStateParser.parseForTesting(..., true)`.
                let pred = super::block_predicate::parse_block_predicate(reader)?;
                Ok(ArgValue::BlockPredicate(pred))
            }
            ArgumentType::GameMode => {
                let s = reader.read_unquoted_string();
                // `GameModeArgument` : noms complets + alias Vanilla
                // (`s`/`c`/`a`/`sp`), cf. `gamerules::GameMode::parse`.
                match GameMode::parse(&s) {
                    Some(m) => Ok(ArgValue::GameMode(m)),
                    None => Err(reader.error(format!("Unknown game mode: {}", s))),
                }
            }
            ArgumentType::Time { min } => {
                let value = reader.read_float()?;
                let unit = reader.read_unquoted_string();
                let mult = match unit.as_str() {
                    "" | "t" => 1.0f32,
                    "s" => 20.0,
                    "d" => 24000.0,
                    // `ERROR_INVALID_UNIT.create()` : sans contexte (Vanilla).
                    _ => return Err(CommandSyntaxException::simple("Invalid unit")),
                };
                let ticks = (value * mult).round() as i32;
                if let Some(min) = min {
                    if ticks < min {
                        // `ERROR_TICK_COUNT_TOO_LOW.create(j, min)` : sans contexte.
                        return Err(CommandSyntaxException::simple(format!(
                            "Tick count must not be less than {}, found {}",
                            min, ticks
                        )));
                    }
                }
                Ok(ArgValue::Time(ticks))
            }
            ArgumentType::Weather => {
                let s = reader.read_unquoted_string();
                match Weather::parse(&s) {
                    Some(w) => Ok(ArgValue::Weather(w)),
                    None => Err(reader.error(format!("Invalid value \"{}\"", s))),
                }
            }
            ArgumentType::Entity => {
                // `EntityArgument` : sélecteur (`@s`, `@p`, …) ou nom de
                // joueur. `read_unquoted_string` s'arrête sur `@` ; on lit
                // donc jusqu'à l'espace (les chaînes quotées restent gérées).
                if matches!(reader.peek(), Some('"') | Some('\'')) {
                    Ok(ArgValue::Entity(reader.read_string()?))
                } else {
                    let raw = reader.read_until_space();
                    if raw.is_empty() {
                        return Err(reader.error("Expected entity"));
                    }
                    Ok(ArgValue::Entity(raw))
                }
            }
            ArgumentType::EntitySummon => {
                // `EntitySummonArgument` Vanilla : identifiant de ressource
                // (`minecraft:zombie`) — `read_string` s'arrête au `:`.
                // Les chaînes quotées restent acceptées (compatibilité de
                // l'extension `/summon "item"`).
                if matches!(reader.peek(), Some('"') | Some('\'')) {
                    Ok(ArgValue::Entity(reader.read_string()?))
                } else {
                    Ok(ArgValue::Entity(reader.read_resource_location()))
                }
            }
            ArgumentType::Structure | ArgumentType::Biome | ArgumentType::Poi => {
                // `ResourceOrTagArgument.parse` : `#` optionnel, identifiant
                // validé (`Invalid ID` sinon), tag conservé avec son `#`.
                let value = reader.read_resource_or_tag()?;
                let location = value.location();
                let full = format!("{}:{}", location.namespace, location.path);
                let is_tag = value.is_tag();
                // `ResourceOrTagArgument` biome résout le registre dès le
                // parse (`REGISTRY.get`), contrairement à
                // `ResourceOrTagKeyArgument` (structure).
                if *self == ArgumentType::Biome && !is_tag {
                    match crate::world::gen::biome::biome_registry() {
                        Ok(registry) if registry.id(&full).is_none() => {
                            return Err(reader.error(format!(
                                "Can't find element '{}' of type 'minecraft:worldgen/biome'",
                                full
                            )));
                        }
                        Ok(_) => {}
                        Err(e) => return Err(reader.error(e)),
                    }
                }
                Ok(ArgValue::Str(if is_tag {
                    format!("#{}", full)
                } else {
                    full
                }))
            }
            ArgumentType::MobEffect => {
                // `ResourceArgument.resource(Registries.MOB_EFFECT)` : `Invalid
                // ID` puis `Unknown effect` si absent du registre.
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                if mob_effect(&full).is_none() {
                    return Err(reader.error(format!("Unknown effect '{}'", full)));
                }
                Ok(ArgValue::Str(full))
            }
            ArgumentType::Enchantment => {
                // `ResourceArgument.resource(Registries.ENCHANTMENT)` :
                // résolution immédiate dans le registre (`ResourceArgument`
                // lève `ERROR_UNKNOWN_RESOURCE`).
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                if crate::minecraft_data::enchantment(&full).is_none() {
                    return Err(reader.error(format!(
                        "Can't find element '{}' of type 'minecraft:enchantment'",
                        full
                    )));
                }
                Ok(ArgValue::Str(full))
            }
            ArgumentType::Sound => {
                // `ResourceLocationArgument.id()` : identifiant valide, pas de
                // validation de registre (le serveur n'impose pas que le son
                // existe côté client, comme Vanilla).
                let location = reader.read_resource_location_checked()?;
                Ok(ArgValue::Str(format!(
                    "{}:{}",
                    location.namespace, location.path
                )))
            }
            ArgumentType::Component => {
                // `ComponentArgument.textComponent()` : `Component.Serializer
                // .fromJson(StringReader)` — Gson lit **un** valeur JSON
                // complète depuis le curseur (espaces internes des objets et
                // des chaînes compris) et avance le lecteur jusqu'à sa fin.
                let remaining = reader.remaining();
                if remaining.trim().is_empty() {
                    return Err(reader.error("Invalid chat component: empty"));
                }
                let mut stream =
                    serde_json::Deserializer::from_str(remaining).into_iter::<serde_json::Value>();
                match stream.next() {
                    Some(Ok(_)) => {
                        let len = stream.byte_offset();
                        let raw = remaining[..len].to_string();
                        let cursor = reader.cursor() + len;
                        reader.set_cursor(cursor);
                        Ok(ArgValue::Str(raw))
                    }
                    Some(Err(e)) => {
                        Err(reader.error(format!("Invalid chat component: {}", e)))
                    }
                    None => Err(reader.error("Invalid chat component: empty")),
                }
            }
            ArgumentType::Swizzle => {
                // `SwizzleArgument.parse` : 1..3 caractères parmi `x`,`y`,`z`
                // sans doublon (`arguments.swizzle.invalid` sinon).
                let raw = reader.read_unquoted_string();
                let mut seen = (false, false, false);
                let mut ok = !raw.is_empty();
                for c in raw.chars() {
                    let slot = match c {
                        'x' => 0,
                        'y' => 1,
                        'z' => 2,
                        _ => {
                            ok = false;
                            break;
                        }
                    };
                    if [seen.0, seen.1, seen.2][slot] {
                        ok = false;
                        break;
                    }
                    match slot {
                        0 => seen.0 = true,
                        1 => seen.1 = true,
                        _ => seen.2 = true,
                    }
                }
                if !ok {
                    return Err(reader.error(msg(
                        "arguments.swizzle.invalid",
                        "Invalid swizzle, expected combination of 'x', 'y' and 'z'",
                    )));
                }
                Ok(ArgValue::Str(raw))
            }
            ArgumentType::Anchor => {
                // `EntityAnchorArgument.parse` : `feet` ou `eyes`.
                let raw = reader.read_unquoted_string();
                if raw != "feet" && raw != "eyes" {
                    return Err(reader.error(fmt(
                        "argument.anchor.invalid",
                        "Invalid entity anchor position %s",
                        &[&raw],
                    )));
                }
                Ok(ArgValue::Str(raw))
            }
            ArgumentType::Heightmap => {
                // `HeightmapTypeArgument` : types `keepAfterWorldgen`, en
                // minuscules (`StringRepresentableArgument.convertId`).
                let raw = reader.read_unquoted_string().to_ascii_lowercase();
                if !HEIGHTMAP_TYPES.contains(&raw.as_str()) {
                    // `StringRepresentableArgument` → `argument.enum.invalid`.
                    return Err(reader.error(format!("Invalid value \"{}\"", raw)));
                }
                Ok(ArgValue::Str(raw))
            }
            ArgumentType::IntRange => {
                let range = reader.read_int_range()?;
                Ok(ArgValue::IntRange(range))
            }
            ArgumentType::Particle => {
                // `ParticleArgument.particle` : `ResourceLocation`, résolution
                // dans `BuiltInRegistries.PARTICLE_TYPE`, puis désérialiseur
                // d'option du type (`DustParticleOptions`,
                // `DustColorTransitionOptions`, `BlockParticleOption`,
                // `ItemParticleOption`). Le désérialiseur Java consomme
                // l'espace puis les jetons d'option **dans le même argument**.
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                let Some(name) = particle(&full) else {
                    return Err(reader.error(fmt(
                        "particle.notFound",
                        "Unknown particle: %s",
                        &[&full],
                    )));
                };
                let arg = match location.path.as_str() {
                    "block" | "block_marker" | "falling_dust" => {
                        // `BlockParticleOption.DESERIALIZER` : `expect(' ')` puis
                        // `BlockStateParser.parseForBlock(..., false)`.
                        reader.skip_whitespace();
                        let input = super::block_predicate::parse_block_input(reader)?;
                        ParticleArg::Block {
                            name: full,
                            block_id: input.block,
                        }
                    }
                    "dust" => {
                        // `DustParticleOptions.DESERIALIZER` : 3 floats puis scale.
                        let r = particle_option_float(reader)?;
                        let g = particle_option_float(reader)?;
                        let b = particle_option_float(reader)?;
                        let scale = particle_option_float(reader)?;
                        ParticleArg::Dust {
                            name: full,
                            rgb: particle_rgb(r, g, b),
                            scale: scale.clamp(0.01, 4.0),
                        }
                    }
                    "dust_color_transition" => {
                        // `DustColorTransitionOptions.DESERIALIZER` :
                        // from r,g,b, scale, to r2,g2,b2.
                        let r = particle_option_float(reader)?;
                        let g = particle_option_float(reader)?;
                        let b = particle_option_float(reader)?;
                        let scale = particle_option_float(reader)?;
                        let r2 = particle_option_float(reader)?;
                        let g2 = particle_option_float(reader)?;
                        let b2 = particle_option_float(reader)?;
                        ParticleArg::DustColorTransition {
                            name: full,
                            from: particle_rgb(r, g, b),
                            to: particle_rgb(r2, g2, b2),
                            scale: scale.clamp(0.01, 4.0),
                        }
                    }
                    "item" => {
                        // `ItemParticleOption.DESERIALIZER` : `ItemArgument`
                        // (`ItemParser` : id puis NBT optionnel, conservé
                        // consommé — seule l'icône d'item est rendue).
                        reader.skip_whitespace();
                        let raw = reader.read_resource_location();
                        let Some(item_name) = normalize_resource(&raw) else {
                            return Err(reader.error("Invalid ID"));
                        };
                        let Some(item_id) = crate::minecraft_data::item_id_by_name(&item_name)
                        else {
                            return Err(reader.error(format!("Unknown item '{}'", raw)));
                        };
                        if reader.peek() == Some('{') {
                            let _ = read_nbt_compound_raw(reader);
                        }
                        ParticleArg::Item {
                            name: full,
                            item_id: item_id as u16,
                        }
                    }
                    _ => ParticleArg::Simple(full),
                };
                Ok(ArgValue::Particle(arg))
            }
            ArgumentType::NbtPath => {
                // `NbtPathArgument.nbtPath` : stocké brut, validé par
                // `parse_nbt_path` à l'exécution (clés, index, sélecteurs et
                // motifs SNBT avec espaces éventuels).
                let raw = read_nbt_path_raw(reader);
                if raw.is_empty() {
                    return Err(reader.error("Expected NBT path"));
                }
                Ok(ArgValue::Str(raw))
            }
            ArgumentType::NbtCompound => {
                // `CompoundTagArgument.compoundTag` : compound `{…}` brut,
                // analysé à l'exécution (`argument.nbt.expected.value` sinon).
                let raw = read_nbt_compound_raw(reader);
                match raw {
                    Some(text) if text.starts_with('{') && text.ends_with('}') => {
                        Ok(ArgValue::Str(text))
                    }
                    _ => Err(reader.error(fmt(
                        "argument.nbt.expected.value",
                        "Expected value",
                        &[],
                    ))),
                }
            }
            ArgumentType::TagName => Ok(ArgValue::Str(reader.read_unquoted_string())),
            ArgumentType::Objective => {
                let raw = reader.read_unquoted_string();
                if raw.is_empty() {
                    return Err(reader.error("Expected objective"));
                }
                Ok(ArgValue::Str(raw))
            }
            ArgumentType::Advancement
            | ArgumentType::LootTable
            | ArgumentType::Template
            | ArgumentType::Feature
            | ArgumentType::TemplatePool => {
                // `ResourceLocationArgument.id()` / `ResourceKeyArgument.key` :
                // seul le format est validé, la résolution est faite à
                // l'exécution (messages `advancement.advancementNotFound`,
                // `commands.place.*.invalid`).
                let location = reader.read_resource_location_checked()?;
                Ok(ArgValue::Str(format!(
                    "{}:{}",
                    location.namespace, location.path
                )))
            }
            ArgumentType::GreedyString => {
                // `StringArgumentType.greedyString()` : tout le reste brut,
                // guillemets compris (les arguments SNBT comme `/data`
                // analysent eux-mêmes les chaînes quotées).
                let rest = reader.remaining().to_string();
                reader.set_cursor(reader.cursor() + rest.len());
                Ok(ArgValue::Str(rest))
            }
            ArgumentType::ColumnPos => {
                // `ColumnPosArgument` : `x z` en coordonnées de bloc entières.
                Ok(ArgValue::Pos(reader.read_vec2()?))
            }
            ArgumentType::Angle => {
                // `AngleArgument.parse` : `~` optionnel puis un flottant.
                if !reader.can_read() {
                    return Err(reader.error(msg(
                        "argument.angle.incomplete",
                        "Incomplete (expected 1 angle)",
                    )));
                }
                let raw = reader.read_until_space();
                let (relative, number) = match raw.strip_prefix('~') {
                    Some(rest) => (true, rest),
                    None => (false, raw.as_str()),
                };
                let value = if number.is_empty() {
                    0.0f32
                } else {
                    match number.parse::<f32>() {
                        Ok(v) if v.is_finite() => v,
                        _ => {
                            return Err(reader.error(msg(
                                "argument.angle.invalid",
                                "Invalid angle",
                            )))
                        }
                    }
                };
                Ok(ArgValue::Angle(if relative {
                    crate::command::parser::Coord::Relative(value as f64)
                } else {
                    crate::command::parser::Coord::Absolute(value as f64)
                }))
            }
            ArgumentType::TemplateRotation => {
                let raw = reader.read_unquoted_string();
                match raw.as_str() {
                    "none" | "clockwise_90" | "180" | "counterclockwise_90" => {
                        Ok(ArgValue::Str(raw))
                    }
                    _ => Err(reader.error(format!(
                        "Invalid value \"{}\" (expected one of none, clockwise_90, 180, counterclockwise_90)",
                        raw
                    ))),
                }
            }
            ArgumentType::TemplateMirror => {
                let raw = reader.read_unquoted_string();
                match raw.as_str() {
                    "none" | "left_right" | "front_back" => Ok(ArgValue::Str(raw)),
                    _ => Err(reader.error(format!(
                        "Invalid value \"{}\" (expected one of none, left_right, front_back)",
                        raw
                    ))),
                }
            }
            ArgumentType::Slot => {
                // `SlotArgument.parse` : nom de slot Vanilla, erreur
                // `slot.unknown` sans contexte (`create(s)`).
                let raw = reader.read_unquoted_string();
                match slot_from_name(&raw) {
                    Some(value) => Ok(ArgValue::Int(value)),
                    None => Err(CommandSyntaxException::simple(fmt(
                        "slot.unknown",
                        "Unknown slot '%s'",
                        &[&raw],
                    ))),
                }
            }
            ArgumentType::DamageType => {
                // `ResourceArgument.resource(Registries.DAMAGE_TYPE)` :
                // `ResourceLocation.read` puis résolution immédiate du registre.
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                match parse_damage_type(&full) {
                    Some(full) => Ok(ArgValue::Str(full)),
                    None => Err(reader.error(format!(
                        "Can't find element '{}' of type 'minecraft:damage_type'",
                        full
                    ))),
                }
            }
            ArgumentType::Function => {
                // `FunctionArgument.functions()` : `#` optionnel, puis
                // `ResourceLocation.read` (`arguments.function.unknown` /
                // `arguments.function.tag.unknown` sont levées à l'exécution
                // par `FunctionArgument.getFunctionOrTag`).
                let is_tag = if reader.can_read() && reader.peek() == Some('#') {
                    reader.skip();
                    true
                } else {
                    false
                };
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                Ok(ArgValue::Str(if is_tag {
                    format!("#{full}")
                } else {
                    full
                }))
            }
            ArgumentType::Attribute => {
                // `ResourceArgument.resource(Registries.ATTRIBUTE)` :
                // `ResourceLocation.read` puis résolution immédiate du registre.
                let location = reader.read_resource_location_checked()?;
                let full = format!("{}:{}", location.namespace, location.path);
                if crate::entity::attributes::Attribute::from_id(&full).is_some() {
                    Ok(ArgValue::Str(full))
                } else {
                    Err(reader.error(format!(
                        "Can't find element '{}' of type 'minecraft:attribute'",
                        full
                    )))
                }
            }
            ArgumentType::Uuid => {
                // `UuidArgument.parse` : lit `[-A-Fa-f0-9]+` puis
                // `UUID.fromString` ; échec = `argument.uuid.invalid` sans
                // contexte (`SimpleCommandExceptionType.create`).
                let start = reader.cursor();
                let mut raw = String::new();
                while let Some(c) = reader.peek() {
                    if c == '-' || c.is_ascii_hexdigit() {
                        raw.push(c);
                        reader.skip();
                    } else {
                        break;
                    }
                }
                let _ = start;
                match crate::entity::attributes::parse_uuid(&raw) {
                    Some(uuid) => Ok(ArgValue::Str(
                        crate::entity::attributes::format_uuid(uuid),
                    )),
                    None => {
                        // `UuidArgument` ne consomme pas le curseur en échec.
                        reader.set_cursor(start);
                        Err(CommandSyntaxException::simple(
                            if crate::minecraft_data::lang("argument.uuid.invalid").is_empty() {
                                "Invalid UUID".to_string()
                            } else {
                                crate::minecraft_data::lang("argument.uuid.invalid").to_string()
                            },
                        ))
                    }
                }
            }
        }
    }

    /// `ArgumentType.listSuggestions` : complétions du Tab pour ce type.
    pub fn suggestions(&self, partial: &str, ctx: &SuggestionCtx) -> Vec<String> {
        match *self {
            ArgumentType::Word
            | ArgumentType::String
            | ArgumentType::Integer { .. }
            | ArgumentType::Double { .. }
            | ArgumentType::Float { .. } => Vec::new(),
            ArgumentType::Bool => suggest_literals(&["true", "false"], partial),
            ArgumentType::Pos | ArgumentType::BlockPos => {
                suggest_coordinates(partial, ctx.player_pos)
            }
            // `Vec2Argument` : `suggest2DCoordinates` (`x z`, `%.2f`).
            ArgumentType::Vec2 => {
                let x = format!("{:.2}", ctx.player_pos[0]);
                let z = format!("{:.2}", ctx.player_pos[2]);
                let mut out = Vec::new();
                if partial.is_empty() {
                    out.push(x.clone());
                    out.push(format!("{} {}", x, z));
                } else {
                    let parts: Vec<&str> = partial.split(' ').collect();
                    if parts.len() == 1 {
                        out.push(format!("{} {}", parts[0], z));
                    }
                }
                out.retain(|c| matches_substr(partial, c));
                out
            }
            ArgumentType::Item => suggest_resources(&item_names(), partial),
            ArgumentType::Block => suggest_resources(&block_names(), partial),
            // `BlockStateParser.fillSuggestions(forTesting = true)` : blocs et
            // tags de blocs (`#…`).
            ArgumentType::BlockPredicate => suggest_resource_or_tag(
                &block_names(),
                &block_tag_names_prefixed(),
                partial,
            ),
            ArgumentType::GameMode => suggest_literals(&GameMode::all(), partial),
            ArgumentType::Time { .. } => {
                // `TimeArgument.listSuggestions` : unités après un préfixe numérique.
                let num_len = partial
                    .char_indices()
                    .take_while(|(_, c)| c.is_ascii_digit() || *c == '.' || *c == '-')
                    .last()
                    .map(|(i, c)| i + c.len_utf8())
                    .unwrap_or(0);
                let (num, unit) = partial.split_at(num_len);
                if num.is_empty() || num.parse::<f32>().is_err() {
                    return Vec::new();
                }
                let mut out = Vec::new();
                for u in ["d", "s", "t"] {
                    if u.starts_with(unit) {
                        out.push(format!("{}{}", num, u));
                    }
                }
                out
            }
            ArgumentType::Weather => suggest_literals(&Weather::all(), partial),
            ArgumentType::Entity => {
                let p = partial.to_ascii_lowercase();
                let name = ctx.player_name.to_ascii_lowercase();
                if name.starts_with(&p) {
                    vec![ctx.player_name.clone()]
                } else {
                    Vec::new()
                }
            }
            ArgumentType::ScoreHolder => {
                let p = partial.to_ascii_lowercase();
                let mut out = Vec::new();
                for selector in ["@p", "@s", "@a", "@r"] {
                    if selector.starts_with(&p) {
                        out.push(selector.to_string());
                    }
                }
                if ctx.player_name.to_ascii_lowercase().starts_with(&p) {
                    out.push(ctx.player_name.clone());
                }
                out
            }
            ArgumentType::ResourceLocation => Vec::new(),
            ArgumentType::Dimension => suggest_literals(
                &[
                    "minecraft:overworld",
                    "minecraft:the_nether",
                    "minecraft:the_end",
                ],
                partial,
            ),
            ArgumentType::EntitySummon => {
                // Extension `item` + mobs vivants implémentés (P5a).
                let mut names = vec!["minecraft:item".to_string()];
                names.extend(
                    crate::entity::registry::MobKind::ALL
                        .iter()
                        .map(|k| k.name().to_string()),
                );
                names.sort();
                names.dedup();
                suggest_resources(&names, partial)
            }
            ArgumentType::Structure => suggest_resource_or_tag(
                &structure_names(),
                &[],
                partial,
            ),
            ArgumentType::Biome => suggest_resource_or_tag(
                &biome_names(),
                &biome_tag_names(),
                partial,
            ),
            ArgumentType::Poi => {
                let names: Vec<String> = crate::world::poi::PoiType::ALL
                    .iter()
                    .map(|k| format!("minecraft:{}", k.id()))
                    .collect();
                suggest_resources(&names, partial)
            }
            ArgumentType::MobEffect => suggest_resources(&mob_effect_names(), partial),
            ArgumentType::Attribute => {
                let names: Vec<String> = crate::entity::attributes::Attribute::ALL
                    .iter()
                    .map(|a| a.id().to_string())
                    .collect();
                suggest_resources(&names, partial)
            }
            ArgumentType::Uuid => Vec::new(),
            ArgumentType::Enchantment => suggest_resources(&enchantment_names(), partial),
            ArgumentType::Sound => suggest_resources(&sound_names(), partial),
            // `ComponentArgument` n'a pas de suggestions (saisie libre).
            ArgumentType::Component => Vec::new(),
            // `SwizzleArgument` : combinaisons les plus courantes.
            ArgumentType::Swizzle => {
                let p = partial.to_ascii_lowercase();
                ["x", "xz", "xy", "xyz", "y", "yz", "z"]
                    .iter()
                    .filter(|s| s.starts_with(&p))
                    .map(|s| s.to_string())
                    .collect()
            }
            ArgumentType::Anchor => {
                let p = partial.to_ascii_lowercase();
                ["feet", "eyes"]
                    .iter()
                    .filter(|s| s.starts_with(&p))
                    .map(|s| s.to_string())
                    .collect()
            }
            ArgumentType::Heightmap => {
                let p = partial.to_ascii_lowercase();
                HEIGHTMAP_TYPES
                    .iter()
                    .filter(|s| s.starts_with(&p))
                    .map(|s| s.to_string())
                    .collect()
            }
            ArgumentType::IntRange => Vec::new(),
            ArgumentType::Particle => suggest_resources(&particle_names(), partial),
            ArgumentType::NbtPath | ArgumentType::NbtCompound => Vec::new(),
            ArgumentType::TagName => {
                let p = partial.to_ascii_lowercase();
                ctx.player_tags
                    .iter()
                    .filter(|t| t.to_ascii_lowercase().starts_with(&p))
                    .cloned()
                    .collect()
            }
            ArgumentType::Objective => {
                let p = partial.to_ascii_lowercase();
                ctx.objectives
                    .iter()
                    .filter(|o| o.to_ascii_lowercase().starts_with(&p))
                    .cloned()
                    .collect()
            }
            ArgumentType::Advancement => {
                // `SUGGEST_ADVANCEMENTS` : tous les advancements du registre.
                let names: Vec<String> = crate::minecraft_data::advancement_registry()
                    .iter()
                    .map(|def| format!("minecraft:{}", def.id))
                    .collect();
                suggest_resources(&names, partial)
            }
            ArgumentType::LootTable => {
                // `SUGGEST_LOOT_TABLE` : tables du registre de butin.
                let mut names = Vec::new();
                for index in 0..crate::minecraft_data::loot::table_count() {
                    if let Some(name) = crate::minecraft_data::loot::table_name(index as u16) {
                        names.push(format!(
                            "minecraft:{}",
                            name.strip_prefix("minecraft:").unwrap_or(name)
                        ));
                    }
                }
                names.sort();
                names.dedup();
                suggest_resources(&names, partial)
            }
            ArgumentType::Template => suggest_resources(&template_names(), partial),
            ArgumentType::Feature => suggest_resources(&feature_names(), partial),
            ArgumentType::TemplatePool => suggest_resources(&template_pool_names(), partial),
            ArgumentType::GreedyString => Vec::new(),
            ArgumentType::ColumnPos => {
                // `suggest2DCoordinates` (`x z`), `^ ^` pour le repère local.
                if partial.starts_with('^') {
                    let candidate = "^ ^";
                    return if candidate.starts_with(partial) {
                        vec![candidate.to_string()]
                    } else {
                        Vec::new()
                    };
                }
                let x = ctx.player_pos[0].floor() as i64;
                let z = ctx.player_pos[2].floor() as i64;
                let candidates = [format!("{}", x), format!("{} {}", x, z)];
                candidates
                    .iter()
                    .filter(|c| c.starts_with(partial))
                    .cloned()
                    .collect()
            }
            ArgumentType::Angle => {
                let p = partial.to_ascii_lowercase();
                ["~", "0"].iter()
                    .filter(|s| s.starts_with(&p))
                    .map(|s| s.to_string())
                    .collect()
            }
            ArgumentType::TemplateRotation => {
                suggest_literals(
                    &["none", "clockwise_90", "180", "counterclockwise_90"],
                    partial,
                )
            }
            ArgumentType::TemplateMirror => {
                suggest_literals(&["none", "left_right", "front_back"], partial)
            }
            ArgumentType::Slot => {
                let p = partial.to_ascii_lowercase();
                slot_names()
                    .into_iter()
                    .filter(|name| name.to_ascii_lowercase().starts_with(&p))
                    .collect()
            }
            ArgumentType::DamageType => {
                let names: Vec<String> = DAMAGE_TYPE_NAMES
                    .iter()
                    .map(|name| format!("minecraft:{name}"))
                    .collect();
                suggest_resources(&names, partial)
            }
            ArgumentType::Function => Vec::new(),
            // `Vec2Argument` : coordonnées absolues ou relatives (`~ ~`).
            ArgumentType::Rotation => {
                let mut out = Vec::new();
                if "~ ~".starts_with(partial) || partial.is_empty() {
                    out.push("~ ~".to_string());
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
    }

    #[test]
    fn item_et_block_resolus() {
        data();
        let mut r = StringReader::new("minecraft:stone");
        assert_eq!(
            ArgumentType::Item.parse(&mut r).unwrap(),
            ArgValue::Item("stone".into())
        );
        let mut r = StringReader::new("stone");
        match ArgumentType::Block.parse(&mut r).unwrap() {
            ArgValue::Block(input) => assert_eq!(input.name, "stone"),
            other => panic!("attendu un bloc, trouvé {other:?}"),
        }
        let mut r = StringReader::new("blob_xyz");
        let e = ArgumentType::Item.parse(&mut r).unwrap_err();
        assert_eq!(e.message, "Unknown item 'blob_xyz'");
        assert!(e.cursor.is_some());
        let mut r = StringReader::new("blob_xyz");
        assert_eq!(
            ArgumentType::Block.parse(&mut r).unwrap_err().message,
            "Unknown block type 'minecraft:blob_xyz'"
        );
        // Namespace inconnu.
        let mut r = StringReader::new("other:stone");
        assert_eq!(
            ArgumentType::Item.parse(&mut r).unwrap_err().message,
            "Unknown item 'other:stone'"
        );
    }

    #[test]
    fn gamemode_time_weather() {
        let mut r = StringReader::new("creative");
        assert_eq!(
            ArgumentType::GameMode.parse(&mut r).unwrap(),
            ArgValue::GameMode(GameMode::Creative)
        );
        let mut r = StringReader::new("nope");
        assert_eq!(
            ArgumentType::GameMode.parse(&mut r).unwrap_err().message,
            "Unknown game mode: nope"
        );

        let mut r = StringReader::new("1d");
        assert_eq!(
            ArgumentType::Time { min: None }.parse(&mut r).unwrap(),
            ArgValue::Time(24000)
        );
        let mut r = StringReader::new("5s");
        assert_eq!(
            ArgumentType::Time { min: None }.parse(&mut r).unwrap(),
            ArgValue::Time(100)
        );
        let mut r = StringReader::new("7");
        assert_eq!(
            ArgumentType::Time { min: None }.parse(&mut r).unwrap(),
            ArgValue::Time(7)
        );
        let mut r = StringReader::new("0");
        assert_eq!(
            ArgumentType::Time { min: Some(1) }
                .parse(&mut r)
                .unwrap_err()
                .message,
            "Tick count must not be less than 1, found 0"
        );
        let mut r = StringReader::new("xyz");
        assert_eq!(
            ArgumentType::Time { min: None }
                .parse(&mut r)
                .unwrap_err()
                .message,
            "Expected float"
        );
        let mut r = StringReader::new("5x");
        assert_eq!(
            ArgumentType::Time { min: None }
                .parse(&mut r)
                .unwrap_err()
                .message,
            "Invalid unit"
        );

        let mut r = StringReader::new("thunder");
        assert_eq!(
            ArgumentType::Weather.parse(&mut r).unwrap(),
            ArgValue::Weather(Weather::Thunder)
        );
        let mut r = StringReader::new("sunny");
        assert_eq!(
            ArgumentType::Weather.parse(&mut r).unwrap_err().message,
            "Invalid value \"sunny\""
        );
    }

    #[test]
    fn integer_borne() {
        let mut r = StringReader::new("0");
        assert_eq!(
            ArgumentType::Integer {
                min: Some(1),
                max: None
            }
            .parse(&mut r)
            .unwrap_err()
            .message,
            "Integer must not be less than 1, found 0"
        );
        let mut r = StringReader::new("65");
        assert_eq!(
            ArgumentType::Integer {
                min: None,
                max: Some(64)
            }
            .parse(&mut r)
            .unwrap_err()
            .message,
            "Integer must not be greater than 64, found 65"
        );
    }

    #[test]
    fn suggestions_items_et_blocks() {
        data();
        let ctx = SuggestionCtx::default();
        let all = ArgumentType::Item.suggestions("minecraft:", &ctx);
        assert!(all.iter().any(|s| s == "minecraft:stone"));
        assert!(all.iter().all(|s| s.starts_with("minecraft:")));
        // Préfixe sans namespace : `stone` matche le chemin.
        let some = ArgumentType::Item.suggestions("stone", &ctx);
        assert!(some.iter().any(|s| s == "minecraft:stone"));
        // Segment `_` : `oak` matche `stripped_oak_log`.
        let some = ArgumentType::Item.suggestions("oak", &ctx);
        assert!(some.iter().any(|s| s.contains("oak")));

        let blocks = ArgumentType::Block.suggestions("minecraft:diam", &ctx);
        assert!(blocks.iter().any(|s| s == "minecraft:diamond_ore"));
    }

    #[test]
    fn suggestions_diverses() {
        let ctx = SuggestionCtx::default();
        assert_eq!(
            ArgumentType::GameMode.suggestions("cr", &ctx),
            vec!["creative".to_string()]
        );
        assert_eq!(
            ArgumentType::Weather.suggestions("", &ctx),
            vec![
                "clear".to_string(),
                "rain".to_string(),
                "thunder".to_string()
            ]
        );
        assert_eq!(
            ArgumentType::Time { min: None }.suggestions("5", &ctx),
            vec!["5d".to_string(), "5s".to_string(), "5t".to_string()]
        );
        assert!(ArgumentType::Time { min: None }
            .suggestions("", &ctx)
            .is_empty());
        assert_eq!(
            ArgumentType::Bool.suggestions("t", &ctx),
            vec!["true".to_string()]
        );
        assert_eq!(
            ArgumentType::Pos.suggestions(
                "",
                &SuggestionCtx {
                    player_name: "P".into(),
                    player_pos: [8.5, 100.0, 8.5],
                    player_tags: Vec::new(),
                    objectives: Vec::new(),
                    bossbars: Vec::new(),
                    datapacks_enabled: Vec::new(),
                    datapacks_available: Vec::new(),
                }
            ),
            vec!["8".to_string(), "8 100".to_string(), "8 100 8".to_string()]
        );
    }

    #[test]
    fn suggestions_entity_summon_mobs() {
        // `/summon` propose l'extension `item` **et** les mobs implémentés
        // (P5a + P5b).
        let ctx = SuggestionCtx::default();
        let all = ArgumentType::EntitySummon.suggestions("", &ctx);
        assert!(all.contains(&"minecraft:item".to_string()), "{all:?}");
        for mob in [
            "minecraft:cow",
            "minecraft:pig",
            "minecraft:sheep",
            "minecraft:zombie",
            "minecraft:skeleton",
            "minecraft:creeper",
            "minecraft:spider",
            "minecraft:enderman",
            "minecraft:chicken",
            "minecraft:rabbit",
        ] {
            assert!(all.contains(&mob.to_string()), "{all:?}");
        }
        // Préfixe partiel (registre complet 1.20.1 : les variantes zombie*).
        assert_eq!(
            ArgumentType::EntitySummon.suggestions("zomb", &ctx),
            vec![
                "minecraft:zombie".to_string(),
                "minecraft:zombie_horse".to_string(),
                "minecraft:zombie_villager".to_string(),
                "minecraft:zombified_piglin".to_string(),
            ]
        );
        assert_eq!(
            ArgumentType::EntitySummon.suggestions("chick", &ctx),
            vec!["minecraft:chicken".to_string()]
        );
    }

    #[test]
    fn heightmap_argument_types_et_suggestions() {
        use super::SuggestionCtx;
        let mut r = StringReader::new("motion_blocking_no_leaves");
        assert_eq!(
            ArgumentType::Heightmap.parse(&mut r).unwrap(),
            ArgValue::Str("motion_blocking_no_leaves".to_string())
        );
        let mut r = StringReader::new("WORLD_SURFACE");
        assert_eq!(
            ArgumentType::Heightmap.parse(&mut r).unwrap(),
            ArgValue::Str("world_surface".to_string()),
            "convertId minuscule"
        );
        let mut r = StringReader::new("nope");
        assert_eq!(
            ArgumentType::Heightmap.parse(&mut r).unwrap_err().message,
            "Invalid value \"nope\""
        );
        let ctx = SuggestionCtx::default();
        let all = ArgumentType::Heightmap.suggestions("", &ctx);
        for name in [
            "world_surface",
            "ocean_floor",
            "motion_blocking",
            "motion_blocking_no_leaves",
        ] {
            assert!(all.contains(&name.to_string()), "{all:?}");
        }
        assert_eq!(
            ArgumentType::Heightmap.suggestions("motion_", &ctx),
            vec![
                "motion_blocking".to_string(),
                "motion_blocking_no_leaves".to_string()
            ]
        );
    }

    #[test]
    fn execute_arguments_swizzle_anchor_particle() {
        data();
        let mut r = StringReader::new("xz");
        assert_eq!(
            ArgumentType::Swizzle.parse(&mut r).unwrap(),
            ArgValue::Str("xz".into())
        );
        let mut r = StringReader::new("xzz");
        assert_eq!(
            ArgumentType::Swizzle.parse(&mut r).unwrap_err().message,
            "Invalid swizzle, expected combination of 'x', 'y' and 'z'"
        );
        let mut r = StringReader::new("head");
        assert_eq!(
            ArgumentType::Anchor.parse(&mut r).unwrap_err().message,
            "Invalid entity anchor position head"
        );
        let mut r = StringReader::new("eyes");
        assert_eq!(
            ArgumentType::Anchor.parse(&mut r).unwrap(),
            ArgValue::Str("eyes".into())
        );
        let mut r = StringReader::new("..5");
        assert_eq!(
            ArgumentType::IntRange.parse(&mut r).unwrap(),
            ArgValue::IntRange(crate::command::parser::IntRange {
                min: None,
                max: Some(5)
            })
        );

        let mut r = StringReader::new("minecraft:flame");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::Simple("minecraft:flame".into()))
        );
        let mut r = StringReader::new("minecraft:inconnu");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap_err().message,
            "Unknown particle: minecraft:inconnu"
        );
        // Options de `ParticleArgument` : bloc, dust, dust_color_transition, item.
        let mut r = StringReader::new("block minecraft:stone");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::Block {
                name: "minecraft:block".into(),
                block_id: crate::minecraft_data::id_by_name("stone").unwrap(),
            })
        );
        assert!(!r.can_read(), "le jeton d'option est consommé");
        let mut r = StringReader::new("dust 1 0 0 2.5");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::Dust {
                name: "minecraft:dust".into(),
                rgb: 0xFF0000,
                scale: 2.5,
            })
        );
        let mut r = StringReader::new("dust 0 0 0 9");
        match ArgumentType::Particle.parse(&mut r).unwrap() {
            ArgValue::Particle(ParticleArg::Dust { scale, .. }) => {
                assert_eq!(scale, 4.0, "échelle bornée 0,01..4");
            }
            other => panic!("{other:?}"),
        }
        let mut r = StringReader::new("dust_color_transition 1 0 0 1 0 1 0");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::DustColorTransition {
                name: "minecraft:dust_color_transition".into(),
                from: 0xFF0000,
                to: 0x00FF00,
                scale: 1.0,
            })
        );
        let apple = crate::minecraft_data::item_id_by_name("apple").unwrap() as u16;
        let mut r = StringReader::new("item minecraft:apple");
        assert_eq!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::Item {
                name: "minecraft:item".into(),
                item_id: apple,
            })
        );
        // Option manquante : `block` sans état échoue.
        let mut r = StringReader::new("block");
        assert!(ArgumentType::Particle.parse(&mut r).is_err());
        // Le paquet `block` valide les propriétés (`oak_stairs[facing=east]`).
        let mut r = StringReader::new("block minecraft:oak_stairs[facing=east]");
        assert!(matches!(
            ArgumentType::Particle.parse(&mut r).unwrap(),
            ArgValue::Particle(ParticleArg::Block { .. })
        ));

        let ctx = SuggestionCtx::default();
        let all = ArgumentType::Particle.suggestions("", &ctx);
        assert_eq!(all.len(), PARTICLE_NAMES.len());
        assert!(all.contains(&"minecraft:sculk_charge".to_string()));
        assert_eq!(
            ArgumentType::Particle.suggestions("minecraft:scr", &ctx),
            vec!["minecraft:scrape".to_string()]
        );
        assert_eq!(
            ArgumentType::Swizzle.suggestions("x", &ctx),
            vec![
                "x".to_string(),
                "xz".to_string(),
                "xy".to_string(),
                "xyz".to_string()
            ]
        );
    }

    #[test]
    fn matches_substr_vanilla() {
        assert!(matches_substr("oak", "stripped_oak_log"));
        assert!(matches_substr("oak", "oak_planks"));
        assert!(!matches_substr("oak", "stone"));
        assert!(matches_substr("", "anything"));
    }

    #[test]
    fn locate_et_effect_arguments() {
        data();
        // `ResourceOrTagArgument` : ressource et tag, namespace implicite.
        let mut r = StringReader::new("desert_pyramid");
        assert_eq!(
            ArgumentType::Structure.parse(&mut r).unwrap(),
            ArgValue::Str("minecraft:desert_pyramid".into())
        );
        let mut r = StringReader::new("#minecraft:is_overworld");
        assert_eq!(
            ArgumentType::Biome.parse(&mut r).unwrap(),
            ArgValue::Str("#minecraft:is_overworld".into())
        );
        let mut r = StringReader::new("Bad");
        let e = ArgumentType::Biome.parse(&mut r).unwrap_err();
        assert_eq!(e.message, "Invalid ID");

        // `ResourceArgument(Registries.MOB_EFFECT)`.
        let mut r = StringReader::new("minecraft:speed");
        assert_eq!(
            ArgumentType::MobEffect.parse(&mut r).unwrap(),
            ArgValue::Str("minecraft:speed".into())
        );
        let mut r = StringReader::new("minecraft:inconnu");
        assert_eq!(
            ArgumentType::MobEffect.parse(&mut r).unwrap_err().message,
            "Unknown effect 'minecraft:inconnu'"
        );
        assert_eq!(mob_effect("instant_health"), Some(("instant_health", true)));
        assert_eq!(mob_effect("speed"), Some(("speed", false)));

        let ctx = SuggestionCtx::default();
        let biomes = ArgumentType::Biome.suggestions("minecraft:pl", &ctx);
        assert!(biomes.contains(&"minecraft:plains".to_string()), "{biomes:?}");
        let effects = ArgumentType::MobEffect.suggestions("minecraft:in", &ctx);
        assert!(
            effects.contains(&"minecraft:instant_health".to_string()),
            "{effects:?}"
        );
    }
}
