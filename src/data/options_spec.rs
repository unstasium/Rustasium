// data/options_spec.rs - Spécification des options (portage OptionInstance de
// Minecraft 1.20.1) : identifiants `Opt`, captions vanilla, description des
// widgets, cellules/lignes et valeurs par défaut.
//
// Les captions et formats de valeurs proviennent de `language.json` (via
// `crate::minecraft_data::lang`) avec un repli anglais identique à
// `assets/minecraft/lang/en_us.json` 1.20.1 ; l'état persistant
// (`OptionsState`), la géométrie de liste et la construction des écrans restent
// dans `crate::options`, qui réexporte ces types pour la compatibilité.

use std::borrow::Cow;

use crate::minecraft_data::lang;

/// Widget d'option affiché.
pub enum Widget {
    Slider {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        percent: bool,
        int: bool,
    },
    Cycle {
        labels: Vec<Cow<'static, str>>,
        index: usize,
    },
    Plain,
}

/// Cellule = option + caption + widget.
pub struct Cell {
    pub opt: Opt,
    pub caption: &'static str,
    pub widget: Widget,
}

impl Cell {
    pub fn label(&self) -> String {
        match &self.widget {
            Widget::Slider {
                value,
                percent,
                int,
                ..
            } => {
                // `options.chat.delay` / `options.chat.delay_none` : le formateur
                // Vanilla fournit le libellé complet (« Chat Delay: None »…).
                if self.opt == Opt::ChatDelay {
                    return chat_delay_label(*value);
                }
                let v = if *percent {
                    format!("{}%", (value * 100.0).round() as i64)
                } else {
                    slider_value(self.opt, *value, *int)
                };
                // `options.generic_value` / `options.percent_value` : « %s: %s ».
                format!("{}: {}", self.caption, v)
            }
            Widget::Cycle { labels, index } => {
                format!(
                    "{}: {}",
                    self.caption,
                    labels.get(*index).map(|c| c.as_ref()).unwrap_or("")
                )
            }
            Widget::Plain => self.caption.to_string(),
        }
    }

    pub fn fraction(&self) -> f64 {
        match &self.widget {
            Widget::Slider {
                value, min, max, ..
            } => {
                if (max - min).abs() < 1e-9 {
                    0.0
                } else {
                    ((value - min) / (max - min)).clamp(0.0, 1.0)
                }
            }
            _ => 0.0,
        }
    }
}

/// Une ligne de la liste.
pub enum Entry {
    Big(Cell),
    Small(Cell, Option<Cell>),
}

impl Entry {
    pub(crate) fn map<F: FnMut(&mut Cell)>(&mut self, mut f: F) {
        match self {
            Entry::Big(c) => f(c),
            Entry::Small(a, b) => {
                f(a);
                if let Some(b) = b {
                    f(b);
                }
            }
        }
    }
}

// ── Identifiants d'options ────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Opt {
    // Sound
    MasterVol,
    MusicVol,
    RecordsVol,
    WeatherVol,
    BlocksVol,
    HostileVol,
    NeutralVol,
    PlayerVol,
    AmbientVol,
    VoiceVol,
    ShowSubtitles,
    DirectionalAudio,
    SoundDevice,
    // Video
    FullscreenRes,
    BiomeBlend,
    Graphics,
    RenderDistance,
    PrioritizeChunks,
    SimulationDistance,
    SmoothLighting,
    MaxFramerate,
    VSync,
    ViewBobbing,
    /// `Options.forceUnicodeFont` (bouton de l'écran Langue). Pas dans les
    /// listes d'options, mais persisté dans `options.txt`.
    ForceUnicodeFont,
    GuiScale,
    AttackIndicator,
    Brightness,
    Clouds,
    Fullscreen,
    Particles,
    Mipmaps,
    EntityShadows,
    ScreenEffectScale,
    EntityDistance,
    FovEffects,
    ShowAutosave,
    GlintSpeed,
    GlintStrength,
    // Chat
    ChatVisibility,
    ChatColors,
    ChatLinks,
    ChatLinksPrompt,
    ChatOpacity,
    TextBackgroundOpacity,
    ChatScale,
    ChatLineSpacing,
    ChatDelay,
    ChatWidth,
    ChatHeightFocused,
    ChatHeightUnfocused,
    Narrator,
    AutoSuggestions,
    HideMatchedNames,
    ReducedDebugInfo,
    OnlyShowSecureChat,
    // Accessibility
    HighContrast,
    AutoJump,
    BackgroundForChatOnly,
    NotificationDisplayTime,
    ToggleCrouch,
    ToggleSprint,
    DarknessEffectScale,
    DamageTiltStrength,
    HideLightningFlash,
    DarkMojangStudiosBackground,
    PanoramaSpeed,
    // Mouse
    Sensitivity,
    InvertYMouse,
    MouseWheelSensitivity,
    DiscreteMouseScroll,
    Touchscreen,
    RawMouseInput,
    // Skin Customization
    Cape,
    Jacket,
    LeftSleeve,
    RightSleeve,
    LeftPantsLeg,
    RightPantsLeg,
    Hat,
    MainHand,
    // Controls
    OperatorItemsTab,
    // Online
    RealmsNotifications,
    AllowServerListing,
    // Écran Options principal
    Fov,
}

/// Description d'une option.
pub(crate) enum Spec {
    Slider {
        min: f64,
        max: f64,
        step: f64,
        percent: bool,
        int: bool,
        def: f64,
    },
    Cycle {
        labels: &'static [&'static str],
        def: usize,
    },
    Plain,
}

fn slide(min: f64, max: f64, step: f64, percent: bool, def: f64) -> Spec {
    Spec::Slider {
        min,
        max,
        step,
        percent,
        int: !percent,
        def,
    }
}
fn slide_f(min: f64, max: f64, step: f64, percent: bool, def: f64) -> Spec {
    Spec::Slider {
        min,
        max,
        step,
        percent,
        int: !percent,
        def,
    }
}
fn cyc(labels: &'static [&'static str], def: usize) -> Spec {
    Spec::Cycle { labels, def }
}

const ONOFF: &[&str] = &["OFF", "ON"];

pub(crate) fn spec(opt: Opt) -> Spec {
    match opt {
        // Sound
        Opt::MasterVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::MusicVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::RecordsVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::WeatherVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::BlocksVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::HostileVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::NeutralVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::PlayerVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::AmbientVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::VoiceVol => slide(0.0, 1.0, 0.01, true, 1.0),
        Opt::ShowSubtitles => cyc(ONOFF, 0),
        Opt::DirectionalAudio => cyc(ONOFF, 0),
        // `options.audioDevice.default` : « System Default ».
        Opt::SoundDevice => cyc(&["System Default"], 0),
        // Video
        Opt::FullscreenRes => cyc(&["Current"], 0),
        // `biomeBlendRadius` : `IntRange(0, 7)`, défaut Vanilla 2.
        Opt::BiomeBlend => slide(0.0, 7.0, 1.0, false, 2.0),
        Opt::Graphics => cyc(&["Fast", "Fancy", "Fabulous!"], 1),
        // Vanilla : `IntRange(2, 32)`. Ici **1..128** (demande utilisateur) :
        // au-delà de ~32, le chargeur de chunks asynchrone (vague 6) est requis
        // pour rester fluide.
        Opt::RenderDistance => slide(2.0, 32.0, 1.0, false, 12.0),
        Opt::PrioritizeChunks => cyc(&["Threaded", "Semi Blocking", "Blocking"], 0),
        Opt::SimulationDistance => slide(5.0, 32.0, 1.0, false, 12.0),
        Opt::SmoothLighting => cyc(ONOFF, 1),
        // Défaut Vanilla 1.20.1 : 120 fps (260 = `UNLIMITED_FRAMERATE_CUTOFF`).
        Opt::MaxFramerate => slide(10.0, 260.0, 10.0, false, 120.0),
        Opt::VSync => cyc(ONOFF, 1),
        Opt::ViewBobbing => cyc(ONOFF, 1),
        Opt::ForceUnicodeFont => cyc(ONOFF, 0),
        Opt::GuiScale => cyc(&["Auto", "1", "2", "3", "4"], 0),
        Opt::AttackIndicator => cyc(&["Off", "Crosshair", "Hotbar"], 1),
        Opt::Brightness => slide(0.0, 1.0, 0.01, true, 0.5),
        Opt::Clouds => cyc(&["Off", "Fast", "Fancy"], 2),
        Opt::Fullscreen => cyc(ONOFF, 0),
        Opt::Particles => cyc(&["All", "Decreased", "Minimal"], 0),
        Opt::Mipmaps => slide(0.0, 4.0, 1.0, false, 4.0),
        Opt::EntityShadows => cyc(ONOFF, 1),
        Opt::ScreenEffectScale => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::EntityDistance => slide_f(0.5, 5.0, 0.01, true, 1.0),
        Opt::FovEffects => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::ShowAutosave => cyc(ONOFF, 1),
        // Défauts Vanilla (`glintSpeed` = 0.5, `glintStrength` = 0.75).
        Opt::GlintSpeed => slide_f(0.0, 1.0, 0.01, true, 0.5),
        Opt::GlintStrength => slide_f(0.0, 1.0, 0.01, true, 0.75),
        // Chat
        // `options.chat.visibility.full` = « Shown » (et non « Fully Visible »).
        Opt::ChatVisibility => cyc(&["Shown", "Commands Only", "Hidden"], 0),
        Opt::ChatColors => cyc(ONOFF, 1),
        Opt::ChatLinks => cyc(ONOFF, 1),
        Opt::ChatLinksPrompt => cyc(ONOFF, 1),
        Opt::ChatOpacity => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::TextBackgroundOpacity => slide_f(0.0, 1.0, 0.01, true, 0.5),
        Opt::ChatScale => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::ChatLineSpacing => slide_f(0.0, 1.0, 0.01, true, 0.0),
        // `IntRange(0, 60)` ×0.1 : 0..6 s par pas de 0.1 (Vanilla `chatDelay`).
        Opt::ChatDelay => slide_f(0.0, 6.0, 0.1, false, 0.0),
        Opt::ChatWidth => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::ChatHeightFocused => slide_f(0.0, 1.0, 0.01, true, 1.0),
        // `ChatComponent.defaultUnfocusedPct()` = 0.4375 (Vanilla 1.20.1).
        Opt::ChatHeightUnfocused => slide_f(0.0, 1.0, 0.01, true, 0.4375),
        // `options.narrator.*` : OFF / Narrates All / Narrates Chat / Narrates System.
        Opt::Narrator => cyc(
            &["OFF", "Narrates All", "Narrates Chat", "Narrates System"],
            0,
        ),
        Opt::AutoSuggestions => cyc(ONOFF, 1),
        Opt::HideMatchedNames => cyc(ONOFF, 1),
        Opt::ReducedDebugInfo => cyc(ONOFF, 0),
        Opt::OnlyShowSecureChat => cyc(ONOFF, 0),
        // Accessibility
        Opt::HighContrast => cyc(ONOFF, 0),
        Opt::AutoJump => cyc(ONOFF, 0),
        // `options.accessibility.text_background.{chat,everywhere}` ;
        // `backgroundForChatOnly` vaut `true` par défaut en Vanilla (= « Chat »).
        Opt::BackgroundForChatOnly => cyc(&["Chat", "Everywhere"], 0),
        Opt::NotificationDisplayTime => slide_f(0.0, 1.0, 0.01, true, 1.0),
        // `options.key.hold` / `options.key.toggle`.
        Opt::ToggleCrouch => cyc(&["Hold", "Toggle"], 0),
        Opt::ToggleSprint => cyc(&["Hold", "Toggle"], 0),
        Opt::DarknessEffectScale => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::DamageTiltStrength => slide_f(0.0, 1.0, 0.01, true, 1.0),
        Opt::HideLightningFlash => cyc(ONOFF, 0),
        Opt::DarkMojangStudiosBackground => cyc(ONOFF, 0),
        Opt::PanoramaSpeed => slide_f(0.0, 1.0, 0.01, true, 1.0),
        // Mouse
        Opt::Sensitivity => slide_f(0.0, 1.0, 0.01, true, 0.5),
        Opt::InvertYMouse => cyc(ONOFF, 0),
        Opt::MouseWheelSensitivity => slide_f(1.0, 10.0, 0.01, false, 1.0),
        // `discrete_mouse_scroll` : défaut Vanilla `false`.
        Opt::DiscreteMouseScroll => cyc(ONOFF, 0),
        Opt::Touchscreen => cyc(ONOFF, 0),
        Opt::RawMouseInput => cyc(ONOFF, 1),
        // Skin Customization
        Opt::Cape
        | Opt::Jacket
        | Opt::LeftSleeve
        | Opt::RightSleeve
        | Opt::LeftPantsLeg
        | Opt::RightPantsLeg
        | Opt::Hat => cyc(ONOFF, 1),
        Opt::MainHand => cyc(&["Right", "Left"], 0),
        // Controls
        Opt::OperatorItemsTab => cyc(ONOFF, 0),
        // Online
        Opt::RealmsNotifications => cyc(ONOFF, 1),
        Opt::AllowServerListing => cyc(ONOFF, 1),
        // Options principal
        Opt::Fov => slide(30.0, 110.0, 1.0, false, 70.0),
    }
}

pub(crate) fn spec_default_num(opt: Opt) -> f64 {
    match spec(opt) {
        Spec::Slider { def, .. } => def,
        _ => 0.0,
    }
}
pub(crate) fn spec_default_idx(opt: Opt) -> usize {
    match spec(opt) {
        Spec::Cycle { def, .. } => def,
        _ => 0,
    }
}

/// Clé `options.txt` Vanilla 1.20.1 d'une option (`Options.processOptions`,
/// vérifiée ligne à ligne dans `Options.java`).
pub fn vanilla_key(opt: Opt) -> &'static str {
    match opt {
        // `processOptions` (Options.java 906-1011), dans l'ordre.
        Opt::AutoJump => "autoJump",
        Opt::OperatorItemsTab => "operatorItemsTab",
        Opt::AutoSuggestions => "autoSuggestions",
        Opt::ChatColors => "chatColors",
        Opt::ChatLinks => "chatLinks",
        Opt::ChatLinksPrompt => "chatLinksPrompt",
        Opt::VSync => "enableVsync",
        Opt::EntityShadows => "entityShadows",
        Opt::ForceUnicodeFont => "forceUnicodeFont",
        Opt::DiscreteMouseScroll => "discrete_mouse_scroll",
        Opt::InvertYMouse => "invertYMouse",
        Opt::RealmsNotifications => "realmsNotifications",
        Opt::ReducedDebugInfo => "reducedDebugInfo",
        Opt::ShowSubtitles => "showSubtitles",
        Opt::DirectionalAudio => "directionalAudio",
        Opt::Touchscreen => "touchscreen",
        Opt::Fullscreen => "fullscreen",
        Opt::ViewBobbing => "bobView",
        Opt::ToggleCrouch => "toggleCrouch",
        Opt::ToggleSprint => "toggleSprint",
        Opt::DarkMojangStudiosBackground => "darkMojangStudiosBackground",
        Opt::HideLightningFlash => "hideLightningFlashes",
        Opt::Sensitivity => "mouseSensitivity",
        Opt::Fov => "fov",
        Opt::ScreenEffectScale => "screenEffectScale",
        Opt::FovEffects => "fovEffectScale",
        Opt::DarknessEffectScale => "darknessEffectScale",
        Opt::GlintSpeed => "glintSpeed",
        Opt::GlintStrength => "glintStrength",
        Opt::DamageTiltStrength => "damageTiltStrength",
        Opt::HighContrast => "highContrast",
        Opt::Brightness => "gamma",
        Opt::RenderDistance => "renderDistance",
        Opt::SimulationDistance => "simulationDistance",
        Opt::EntityDistance => "entityDistanceScaling",
        Opt::GuiScale => "guiScale",
        Opt::Particles => "particles",
        Opt::MaxFramerate => "maxFps",
        Opt::Graphics => "graphicsMode",
        Opt::SmoothLighting => "ao",
        Opt::PrioritizeChunks => "prioritizeChunkUpdates",
        Opt::BiomeBlend => "biomeBlendRadius",
        Opt::Clouds => "renderClouds",
        Opt::SoundDevice => "soundDevice",
        Opt::ChatVisibility => "chatVisibility",
        Opt::ChatOpacity => "chatOpacity",
        Opt::ChatLineSpacing => "chatLineSpacing",
        Opt::TextBackgroundOpacity => "textBackgroundOpacity",
        Opt::BackgroundForChatOnly => "backgroundForChatOnly",
        Opt::ChatHeightFocused => "chatHeightFocused",
        Opt::ChatDelay => "chatDelay",
        Opt::ChatHeightUnfocused => "chatHeightUnfocused",
        Opt::ChatScale => "chatScale",
        Opt::ChatWidth => "chatWidth",
        Opt::NotificationDisplayTime => "notificationDisplayTime",
        Opt::Mipmaps => "mipmapLevels",
        Opt::MainHand => "mainHand",
        Opt::AttackIndicator => "attackIndicator",
        Opt::Narrator => "narrator",
        Opt::MouseWheelSensitivity => "mouseWheelSensitivity",
        Opt::RawMouseInput => "rawMouseInput",
        Opt::HideMatchedNames => "hideMatchedNames",
        Opt::ShowAutosave => "showAutosaveIndicator",
        Opt::AllowServerListing => "allowServerListing",
        Opt::OnlyShowSecureChat => "onlyShowSecureChat",
        Opt::PanoramaSpeed => "panoramaScrollSpeed",
        // `soundCategory_<SoundSource.getName()>` (`SoundSource.values()`).
        Opt::MasterVol => "soundCategory_master",
        Opt::MusicVol => "soundCategory_music",
        Opt::RecordsVol => "soundCategory_record",
        Opt::WeatherVol => "soundCategory_weather",
        Opt::BlocksVol => "soundCategory_block",
        Opt::HostileVol => "soundCategory_hostile",
        Opt::NeutralVol => "soundCategory_neutral",
        Opt::PlayerVol => "soundCategory_player",
        Opt::AmbientVol => "soundCategory_ambient",
        Opt::VoiceVol => "soundCategory_voice",
        // `modelPart_<PlayerModelPart.getId()>` (`PlayerModelPart.values()`).
        Opt::Cape => "modelPart_cape",
        Opt::Jacket => "modelPart_jacket",
        Opt::LeftSleeve => "modelPart_left_sleeve",
        Opt::RightSleeve => "modelPart_right_sleeve",
        Opt::LeftPantsLeg => "modelPart_left_pants_leg",
        Opt::RightPantsLeg => "modelPart_right_pants_leg",
        Opt::Hat => "modelPart_hat",
        // Écrit en dernier (`Options.save`), seulement si un mode est choisi.
        Opt::FullscreenRes => "fullscreenResolution",
    }
}

/// L'option est-elle écrite en entier dans `options.txt` (`Codec.INT`) ?
/// Les curseurs entiers Vanilla sont `IntRange` ; tous les autres sliders sont
/// des doubles (`Codec.DOUBLE`), y compris `mouseWheelSensitivity` et
/// `chatDelay` (dont l'affichage arrondit mais dont la valeur est un double).
pub(crate) fn is_int_codec(opt: Opt) -> bool {
    matches!(
        opt,
        Opt::RenderDistance
            | Opt::SimulationDistance
            | Opt::MaxFramerate
            | Opt::Mipmaps
            | Opt::BiomeBlend
    )
}

/// Encodage `options.txt` d'un cycle (`Spec::Cycle`), selon le codec Vanilla.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CycleCodec {
    /// Booléen : index 0 = « false », 1 = « true » (`OptionInstance.BOOLEAN_VALUES`).
    Bool,
    /// `backgroundForChatOnly` : index 0 (« Chat ») = `true`, 1 = `false`.
    BoolChat,
    /// Entier brut (`Codec.INT`) : l'index est la valeur.
    Int,
    /// `renderClouds` : 0 = `"false"`, 1 = `"fast"`, 2 = `"true"` (JSON).
    Cloud,
    /// `mainHand` : 0 = `"right"`, 1 = `"left"` (JSON).
    MainHand,
    /// `soundDevice` : chaîne JSON ("" = défaut système).
    SoundDevice,
}

/// Codec `options.txt` d'un cycle ; `None` pour `FullscreenRes` (traité à part,
/// la valeur est le mode vidéo `fullscreenResolution`).
pub(crate) fn cycle_codec(opt: Opt) -> Option<CycleCodec> {
    Some(match opt {
        Opt::ShowSubtitles
        | Opt::DirectionalAudio
        | Opt::VSync
        | Opt::ViewBobbing
        | Opt::SmoothLighting
        | Opt::EntityShadows
        | Opt::ShowAutosave
        | Opt::Fullscreen
        | Opt::ForceUnicodeFont
        | Opt::ChatColors
        | Opt::ChatLinks
        | Opt::ChatLinksPrompt
        | Opt::AutoSuggestions
        | Opt::HideMatchedNames
        | Opt::ReducedDebugInfo
        | Opt::OnlyShowSecureChat
        | Opt::HighContrast
        | Opt::AutoJump
        | Opt::HideLightningFlash
        | Opt::DarkMojangStudiosBackground
        | Opt::InvertYMouse
        | Opt::DiscreteMouseScroll
        | Opt::Touchscreen
        | Opt::RawMouseInput
        | Opt::Cape
        | Opt::Jacket
        | Opt::LeftSleeve
        | Opt::RightSleeve
        | Opt::LeftPantsLeg
        | Opt::RightPantsLeg
        | Opt::Hat
        | Opt::OperatorItemsTab
        | Opt::RealmsNotifications
        | Opt::AllowServerListing
        | Opt::ToggleCrouch
        | Opt::ToggleSprint => CycleCodec::Bool,
        Opt::BackgroundForChatOnly => CycleCodec::BoolChat,
        Opt::Graphics
        | Opt::PrioritizeChunks
        | Opt::GuiScale
        | Opt::Particles
        | Opt::ChatVisibility
        | Opt::AttackIndicator
        | Opt::Narrator => CycleCodec::Int,
        Opt::Clouds => CycleCodec::Cloud,
        Opt::MainHand => CycleCodec::MainHand,
        Opt::SoundDevice => CycleCodec::SoundDevice,
        Opt::FullscreenRes => return None,
        _ => return None,
    })
}

/// Entrée du fichier `options.txt`, dans l'ordre exact d'`Options.processOptions`
/// (1.20.1). Les options qui ne sont pas des widgets des écrans Options
/// (`resourcePacks`, `tutorialStep`, `glDebugVerbosity`, …) sont des champs
/// d'état de `Options` (souvent bruts, hors `OptionInstance`) écrits et relus
/// par `Options.State` (cf. `options.rs`).
pub(crate) enum VanillaEntry {
    Opt(Opt),
    Lang,
    LastServer,
    /// `resourcePacks` : `List<String>` sérialisée en tableau JSON
    /// (`GSON.toJson`, défaut `[]`), entre `renderClouds` et
    /// `incompatibleResourcePacks`.
    ResourcePacks,
    /// `incompatibleResourcePacks` : idem, défaut `[]`.
    IncompatibleResourcePacks,
    /// `hideServerAddress` : booléen brut (`FieldAccess.process(String, boolean)`),
    /// entre `backgroundForChatOnly` et `advancedItemTooltips`.
    HideServerAddress,
    /// `advancedItemTooltips` : booléen d'état (pas un `OptionInstance`),
    /// écrit entre `hideServerAddress` et `pauseOnLostFocus`.
    AdvancedItemTooltips,
    PauseOnLostFocus,
    /// `overrideWidth` / `overrideHeight` : entiers bruts (`FieldAccess.process(String, int)`),
    /// entre `pauseOnLostFocus` et `chatHeightFocused`.
    OverrideWidth,
    OverrideHeight,
    /// `useNativeTransport` : booléen brut (défaut `true`), entre
    /// `mipmapLevels` et `mainHand`.
    UseNativeTransport,
    /// `tutorialStep` : nom de `TutorialSteps` (`movement`, `find_tree`,
    /// `punch_tree`, `open_inventory`, `craft_planks`, `none`), entre
    /// `narrator` et `mouseWheelSensitivity`.
    TutorialStep,
    /// `glDebugVerbosity` : entier brut (défaut 1), entre `rawMouseInput` et
    /// `skipMultiplayerWarning`.
    GlDebugVerbosity,
    /// `skipMultiplayerWarning`, `skipRealms32bitWarning`, `joinedFirstServer`,
    /// `hideBundleTutorial` : booléens bruts (défaut `false`), intercalés
    /// autour de `hideMatchedNames` / `showAutosaveIndicator`.
    SkipMultiplayerWarning,
    SkipRealms32bitWarning,
    JoinedFirstServer,
    HideBundleTutorial,
    /// `syncChunkWrites` : booléen brut, défaut `Util.getPlatform() == WINDOWS`.
    SyncChunkWrites,
    /// `telemetryOptInExtra` : `OptionInstance<Boolean>` (défaut `false`),
    /// entre `panoramaScrollSpeed` et `onboardAccessibility`.
    TelemetryOptInExtra,
    /// `onboardAccessibility` : booléen brut (défaut `true`).
    OnboardAccessibility,
    Binds,
    FullscreenResolution,
}

/// Noms valides de `TutorialSteps` 1.20.1 (`TutorialSteps.getName()`).
pub const TUTORIAL_STEPS: [&str; 6] = [
    "movement",
    "find_tree",
    "punch_tree",
    "open_inventory",
    "craft_planks",
    "none",
];

/// `TutorialSteps.getByName` : nom inconnu → `none`.
pub fn tutorial_step_by_name(name: &str) -> &'static str {
    TUTORIAL_STEPS
        .iter()
        .find(|step| **step == name)
        .copied()
        .unwrap_or("none")
}

/// Ordre d'écriture de `Options.processOptions` (Options.java 906-1011).
pub(crate) const WRITE_ORDER: &[VanillaEntry] = &[
    VanillaEntry::Opt(Opt::AutoJump),
    VanillaEntry::Opt(Opt::OperatorItemsTab),
    VanillaEntry::Opt(Opt::AutoSuggestions),
    VanillaEntry::Opt(Opt::ChatColors),
    VanillaEntry::Opt(Opt::ChatLinks),
    VanillaEntry::Opt(Opt::ChatLinksPrompt),
    VanillaEntry::Opt(Opt::VSync),
    VanillaEntry::Opt(Opt::EntityShadows),
    VanillaEntry::Opt(Opt::ForceUnicodeFont),
    VanillaEntry::Opt(Opt::DiscreteMouseScroll),
    VanillaEntry::Opt(Opt::InvertYMouse),
    VanillaEntry::Opt(Opt::RealmsNotifications),
    VanillaEntry::Opt(Opt::ReducedDebugInfo),
    VanillaEntry::Opt(Opt::ShowSubtitles),
    VanillaEntry::Opt(Opt::DirectionalAudio),
    VanillaEntry::Opt(Opt::Touchscreen),
    VanillaEntry::Opt(Opt::Fullscreen),
    VanillaEntry::Opt(Opt::ViewBobbing),
    VanillaEntry::Opt(Opt::ToggleCrouch),
    VanillaEntry::Opt(Opt::ToggleSprint),
    VanillaEntry::Opt(Opt::DarkMojangStudiosBackground),
    VanillaEntry::Opt(Opt::HideLightningFlash),
    VanillaEntry::Opt(Opt::Sensitivity),
    VanillaEntry::Opt(Opt::Fov),
    VanillaEntry::Opt(Opt::ScreenEffectScale),
    VanillaEntry::Opt(Opt::FovEffects),
    VanillaEntry::Opt(Opt::DarknessEffectScale),
    VanillaEntry::Opt(Opt::GlintSpeed),
    VanillaEntry::Opt(Opt::GlintStrength),
    VanillaEntry::Opt(Opt::DamageTiltStrength),
    VanillaEntry::Opt(Opt::HighContrast),
    VanillaEntry::Opt(Opt::Brightness),
    VanillaEntry::Opt(Opt::RenderDistance),
    VanillaEntry::Opt(Opt::SimulationDistance),
    VanillaEntry::Opt(Opt::EntityDistance),
    VanillaEntry::Opt(Opt::GuiScale),
    VanillaEntry::Opt(Opt::Particles),
    VanillaEntry::Opt(Opt::MaxFramerate),
    VanillaEntry::Opt(Opt::Graphics),
    VanillaEntry::Opt(Opt::SmoothLighting),
    VanillaEntry::Opt(Opt::PrioritizeChunks),
    VanillaEntry::Opt(Opt::BiomeBlend),
    VanillaEntry::Opt(Opt::Clouds),
    VanillaEntry::ResourcePacks,
    VanillaEntry::IncompatibleResourcePacks,
    VanillaEntry::LastServer,
    VanillaEntry::Lang,
    VanillaEntry::Opt(Opt::SoundDevice),
    VanillaEntry::Opt(Opt::ChatVisibility),
    VanillaEntry::Opt(Opt::ChatOpacity),
    VanillaEntry::Opt(Opt::ChatLineSpacing),
    VanillaEntry::Opt(Opt::TextBackgroundOpacity),
    VanillaEntry::Opt(Opt::BackgroundForChatOnly),
    VanillaEntry::HideServerAddress,
    VanillaEntry::AdvancedItemTooltips,
    VanillaEntry::PauseOnLostFocus,
    VanillaEntry::OverrideWidth,
    VanillaEntry::OverrideHeight,
    VanillaEntry::Opt(Opt::ChatHeightFocused),
    VanillaEntry::Opt(Opt::ChatDelay),
    VanillaEntry::Opt(Opt::ChatHeightUnfocused),
    VanillaEntry::Opt(Opt::ChatScale),
    VanillaEntry::Opt(Opt::ChatWidth),
    VanillaEntry::Opt(Opt::NotificationDisplayTime),
    VanillaEntry::Opt(Opt::Mipmaps),
    VanillaEntry::UseNativeTransport,
    VanillaEntry::Opt(Opt::MainHand),
    VanillaEntry::Opt(Opt::AttackIndicator),
    VanillaEntry::Opt(Opt::Narrator),
    VanillaEntry::TutorialStep,
    VanillaEntry::Opt(Opt::MouseWheelSensitivity),
    VanillaEntry::Opt(Opt::RawMouseInput),
    VanillaEntry::GlDebugVerbosity,
    VanillaEntry::SkipMultiplayerWarning,
    VanillaEntry::SkipRealms32bitWarning,
    VanillaEntry::Opt(Opt::HideMatchedNames),
    VanillaEntry::JoinedFirstServer,
    VanillaEntry::HideBundleTutorial,
    VanillaEntry::SyncChunkWrites,
    VanillaEntry::Opt(Opt::ShowAutosave),
    VanillaEntry::Opt(Opt::AllowServerListing),
    VanillaEntry::Opt(Opt::OnlyShowSecureChat),
    VanillaEntry::Opt(Opt::PanoramaSpeed),
    VanillaEntry::TelemetryOptInExtra,
    VanillaEntry::OnboardAccessibility,
    VanillaEntry::Binds,
    VanillaEntry::Opt(Opt::MasterVol),
    VanillaEntry::Opt(Opt::MusicVol),
    VanillaEntry::Opt(Opt::RecordsVol),
    VanillaEntry::Opt(Opt::WeatherVol),
    VanillaEntry::Opt(Opt::BlocksVol),
    VanillaEntry::Opt(Opt::HostileVol),
    VanillaEntry::Opt(Opt::NeutralVol),
    VanillaEntry::Opt(Opt::PlayerVol),
    VanillaEntry::Opt(Opt::AmbientVol),
    VanillaEntry::Opt(Opt::VoiceVol),
    VanillaEntry::Opt(Opt::Cape),
    VanillaEntry::Opt(Opt::Jacket),
    VanillaEntry::Opt(Opt::LeftSleeve),
    VanillaEntry::Opt(Opt::RightSleeve),
    VanillaEntry::Opt(Opt::LeftPantsLeg),
    VanillaEntry::Opt(Opt::RightPantsLeg),
    VanillaEntry::Opt(Opt::Hat),
    VanillaEntry::FullscreenResolution,
];

/// Option correspondant à une clé `options.txt` (`None` : clé inconnue ou
/// valeur hors option, ex. `version`, `lang`, `key_*`).
pub(crate) fn opt_of_vanilla_key(key: &str) -> Option<Opt> {
    WRITE_ORDER.iter().find_map(|e| match e {
        VanillaEntry::Opt(o) if vanilla_key(*o) == key => Some(*o),
        _ => None,
    })
}

/// Effet numérique de repli pour `OptionsState::get`.
pub fn default_value(opt: Opt) -> f64 {
    spec_default_num(opt)
}

/// Traduction `en_us` d'une clé, ou repli anglais si `language.json` n'est pas
/// chargé (tests, données absentes).
pub fn label(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Remplace le premier `%s` d'un format Vanilla (`options.chunks`, `options.framerate`…).
fn fill_arg(fmt: &str, arg: &str) -> String {
    fmt.replacen("%s", arg, 1)
}

/// Valeur affichée d'un slider (suffixes Vanilla : `options.chunks`, `options.framerate`).
pub fn slider_value(opt: Opt, value: f64, int: bool) -> String {
    match opt {
        // `options.biomeBlendRadius.<2n+1>` (0 = « OFF (Fastest) »).
        Opt::BiomeBlend => match value.round() as i64 {
            0 => "OFF (Fastest)",
            1 => "3x3 (Fast)",
            2 => "5x5 (Normal)",
            3 => "7x7 (High)",
            4 => "9x9 (Very High)",
            5 => "11x11 (Extreme)",
            6 => "13x13 (Showoff)",
            _ => "15x15 (Maximum)",
        }
        .to_string(),
        // `options.gamma.min/default/max` puis valeur entière (Options.gamma).
        Opt::Brightness => {
            let i = (value * 100.0).round() as i64;
            match i {
                0 => "Moody".to_string(),
                50 => "Default".to_string(),
                100 => "Bright".to_string(),
                _ => i.to_string(),
            }
        }
        // `options.chunks` = « %s chunks » (Render/Simulation Distance).
        Opt::RenderDistance | Opt::SimulationDistance => fill_arg(
            label("options.chunks", "%s chunks"),
            &(value.round() as i64).to_string(),
        ),
        // `options.framerate` = « %s fps » ; 260 = `options.framerateLimit.max` (« Unlimited »).
        Opt::MaxFramerate => {
            let v = value.round() as i64;
            if v >= 260 {
                label("options.framerateLimit.max", "Unlimited").to_string()
            } else {
                fill_arg(label("options.framerate", "%s fps"), &v.to_string())
            }
        }
        _ if int => format!("{}", value.round() as i64),
        _ => format!("{:.0}", value),
    }
}

/// `options.chat.delay` : « Chat Delay: None » (0 s) ou « Chat Delay: %s seconds ».
pub fn chat_delay_label(seconds: f64) -> String {
    if seconds <= 0.0 {
        label("options.chat.delay_none", "Chat Delay: None").to_string()
    } else {
        fill_arg(
            label("options.chat.delay", "Chat Delay: %s seconds"),
            &format!("{seconds:.1}"),
        )
    }
}

/// Option active ? Vanilla grise « High Contrast » quand le pack `high_contrast`
/// est absent (`AccessibilityOptionsScreen.init`) ; le moteur n'ayant pas de
/// dépôt de packs, l'option reste grisée.
pub fn option_enabled(opt: Opt) -> bool {
    !matches!(opt, Opt::HighContrast)
}

/// Caption Vanilla 1.20.1 (clé `language.json`, repli anglais exact).
pub fn caption(opt: Opt) -> &'static str {
    let (key, fallback) = caption_key(opt);
    label(key, fallback)
}

/// Clé de traduction Vanilla + repli anglais (`en_us.json` 1.20.1) d'une caption.
pub fn caption_key(opt: Opt) -> (&'static str, &'static str) {
    match opt {
        Opt::MasterVol => ("soundCategory.master", "Master Volume"),
        Opt::MusicVol => ("soundCategory.music", "Music"),
        Opt::RecordsVol => ("soundCategory.record", "Jukebox/Note Blocks"),
        Opt::WeatherVol => ("soundCategory.weather", "Weather"),
        Opt::BlocksVol => ("soundCategory.block", "Blocks"),
        Opt::HostileVol => ("soundCategory.hostile", "Hostile Creatures"),
        Opt::NeutralVol => ("soundCategory.neutral", "Friendly Creatures"),
        Opt::PlayerVol => ("soundCategory.player", "Players"),
        Opt::AmbientVol => ("soundCategory.ambient", "Ambient/Environment"),
        Opt::VoiceVol => ("soundCategory.voice", "Voice/Speech"),
        Opt::ShowSubtitles => ("options.showSubtitles", "Show Subtitles"),
        Opt::DirectionalAudio => ("options.directionalAudio", "Directional Audio"),
        Opt::SoundDevice => ("options.audioDevice", "Device"),
        Opt::FullscreenRes => ("options.fullscreen.resolution", "Fullscreen Resolution"),
        Opt::BiomeBlend => ("options.biomeBlendRadius", "Biome Blend"),
        Opt::Graphics => ("options.graphics", "Graphics"),
        Opt::RenderDistance => ("options.renderDistance", "Render Distance"),
        Opt::PrioritizeChunks => ("options.prioritizeChunkUpdates", "Chunk Builder"),
        Opt::SimulationDistance => ("options.simulationDistance", "Simulation Distance"),
        Opt::SmoothLighting => ("options.ao", "Smooth Lighting"),
        Opt::MaxFramerate => ("options.framerateLimit", "Max Framerate"),
        Opt::VSync => ("options.vsync", "VSync"),
        Opt::ViewBobbing => ("options.viewBobbing", "View Bobbing"),
        Opt::ForceUnicodeFont => ("options.forceUnicodeFont", "Force Unicode Font"),
        Opt::GuiScale => ("options.guiScale", "GUI Scale"),
        Opt::AttackIndicator => ("options.attackIndicator", "Attack Indicator"),
        Opt::Brightness => ("options.gamma", "Brightness"),
        Opt::Clouds => ("options.renderClouds", "Clouds"),
        Opt::Fullscreen => ("options.fullscreen", "Fullscreen"),
        Opt::Particles => ("options.particles", "Particles"),
        Opt::Mipmaps => ("options.mipmapLevels", "Mipmap Levels"),
        Opt::EntityShadows => ("options.entityShadows", "Entity Shadows"),
        Opt::ScreenEffectScale => ("options.screenEffectScale", "Distortion Effects"),
        Opt::EntityDistance => ("options.entityDistanceScaling", "Entity Distance"),
        Opt::FovEffects => ("options.fovEffectScale", "FOV Effects"),
        Opt::ShowAutosave => ("options.autosaveIndicator", "Autosave Indicator"),
        Opt::GlintSpeed => ("options.glintSpeed", "Glint Speed"),
        Opt::GlintStrength => ("options.glintStrength", "Glint Strength"),
        Opt::ChatVisibility => ("options.chat.visibility", "Chat"),
        Opt::ChatColors => ("options.chat.color", "Colors"),
        Opt::ChatLinks => ("options.chat.links", "Web Links"),
        Opt::ChatLinksPrompt => ("options.chat.links.prompt", "Prompt on Links"),
        Opt::ChatOpacity => ("options.chat.opacity", "Chat Text Opacity"),
        Opt::TextBackgroundOpacity => (
            "options.accessibility.text_background_opacity",
            "Text Background Opacity",
        ),
        Opt::ChatScale => ("options.chat.scale", "Chat Text Size"),
        Opt::ChatLineSpacing => ("options.chat.line_spacing", "Line Spacing"),
        // Clé Java de l'OptionInstance ; le libellé affiché vient entièrement du
        // formateur (`options.chat.delay` / `options.chat.delay_none`).
        Opt::ChatDelay => ("options.chat.delay_instant", "Chat Delay"),
        Opt::ChatWidth => ("options.chat.width", "Width"),
        Opt::ChatHeightFocused => ("options.chat.height.focused", "Focused Height"),
        Opt::ChatHeightUnfocused => ("options.chat.height.unfocused", "Unfocused Height"),
        Opt::Narrator => ("options.narrator", "Narrator"),
        Opt::AutoSuggestions => ("options.autoSuggestCommands", "Command Suggestions"),
        Opt::HideMatchedNames => ("options.hideMatchedNames", "Hide Matched Names"),
        Opt::ReducedDebugInfo => ("options.reducedDebugInfo", "Reduced Debug Info"),
        Opt::OnlyShowSecureChat => ("options.onlyShowSecureChat", "Only Show Secure Chat"),
        Opt::HighContrast => ("options.accessibility.high_contrast", "High Contrast"),
        Opt::AutoJump => ("options.autoJump", "Auto-Jump"),
        Opt::BackgroundForChatOnly => ("options.accessibility.text_background", "Text Background"),
        Opt::NotificationDisplayTime => ("options.notifications.display_time", "Notification Time"),
        Opt::ToggleCrouch => ("key.sneak", "Sneak"),
        Opt::ToggleSprint => ("key.sprint", "Sprint"),
        Opt::DarknessEffectScale => ("options.darknessEffectScale", "Darkness Pulsing"),
        Opt::DamageTiltStrength => ("options.damageTiltStrength", "Damage Tilt"),
        Opt::HideLightningFlash => ("options.hideLightningFlashes", "Hide Lightning Flashes"),
        Opt::DarkMojangStudiosBackground => (
            "options.darkMojangStudiosBackgroundColor",
            "Monochrome Logo",
        ),
        Opt::PanoramaSpeed => (
            "options.accessibility.panorama_speed",
            "Panorama Scroll Speed",
        ),
        Opt::Sensitivity => ("options.sensitivity", "Sensitivity"),
        Opt::InvertYMouse => ("options.invertMouse", "Invert Mouse"),
        Opt::MouseWheelSensitivity => ("options.mouseWheelSensitivity", "Scroll Sensitivity"),
        Opt::DiscreteMouseScroll => ("options.discrete_mouse_scroll", "Discrete Scrolling"),
        Opt::Touchscreen => ("options.touchscreen", "Touchscreen Mode"),
        Opt::RawMouseInput => ("options.rawMouseInput", "Raw Input"),
        Opt::Cape => ("options.modelPart.cape", "Cape"),
        Opt::Jacket => ("options.modelPart.jacket", "Jacket"),
        Opt::LeftSleeve => ("options.modelPart.left_sleeve", "Left Sleeve"),
        Opt::RightSleeve => ("options.modelPart.right_sleeve", "Right Sleeve"),
        Opt::LeftPantsLeg => ("options.modelPart.left_pants_leg", "Left Pants Leg"),
        Opt::RightPantsLeg => ("options.modelPart.right_pants_leg", "Right Pants Leg"),
        Opt::Hat => ("options.modelPart.hat", "Hat"),
        Opt::MainHand => ("options.mainHand", "Main Hand"),
        Opt::OperatorItemsTab => ("options.operatorItemsTab", "Operator Items Tab"),
        Opt::RealmsNotifications => ("options.realmsNotifications", "Realms News & Invites"),
        Opt::AllowServerListing => ("options.allowServerListing", "Allow Server Listings"),
        Opt::Fov => ("options.fov", "FOV"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les replis anglais doivent être exactement les valeurs de
    /// `assets/minecraft/lang/en_us.json` (1.20.1) : on lit le fichier si
    /// présent et on vérifie chaque clé — le test est ignoré sans le fichier.
    #[test]
    fn replis_identiques_au_lang_vanilla() {
        let Ok(text) = std::fs::read_to_string("assets/minecraft/lang/en_us.json") else {
            return;
        };
        let Ok(map) = serde_json::from_str::<std::collections::HashMap<String, String>>(&text)
        else {
            return;
        };
        for opt in [
            Opt::MasterVol,
            Opt::MusicVol,
            Opt::RecordsVol,
            Opt::WeatherVol,
            Opt::BlocksVol,
            Opt::HostileVol,
            Opt::NeutralVol,
            Opt::PlayerVol,
            Opt::AmbientVol,
            Opt::VoiceVol,
            Opt::ShowSubtitles,
            Opt::DirectionalAudio,
            Opt::SoundDevice,
            Opt::FullscreenRes,
            Opt::BiomeBlend,
            Opt::Graphics,
            Opt::RenderDistance,
            Opt::PrioritizeChunks,
            Opt::SimulationDistance,
            Opt::SmoothLighting,
            Opt::MaxFramerate,
            Opt::VSync,
            Opt::ViewBobbing,
            Opt::ForceUnicodeFont,
            Opt::GuiScale,
            Opt::AttackIndicator,
            Opt::Brightness,
            Opt::Clouds,
            Opt::Fullscreen,
            Opt::Particles,
            Opt::Mipmaps,
            Opt::EntityShadows,
            Opt::ScreenEffectScale,
            Opt::EntityDistance,
            Opt::FovEffects,
            Opt::ShowAutosave,
            Opt::GlintSpeed,
            Opt::GlintStrength,
            Opt::ChatVisibility,
            Opt::ChatColors,
            Opt::ChatLinks,
            Opt::ChatLinksPrompt,
            Opt::ChatOpacity,
            Opt::TextBackgroundOpacity,
            Opt::ChatScale,
            Opt::ChatLineSpacing,
            Opt::ChatWidth,
            Opt::ChatHeightFocused,
            Opt::ChatHeightUnfocused,
            Opt::Narrator,
            Opt::AutoSuggestions,
            Opt::HideMatchedNames,
            Opt::ReducedDebugInfo,
            Opt::OnlyShowSecureChat,
            Opt::HighContrast,
            Opt::AutoJump,
            Opt::BackgroundForChatOnly,
            Opt::NotificationDisplayTime,
            Opt::ToggleCrouch,
            Opt::ToggleSprint,
            Opt::DarknessEffectScale,
            Opt::DamageTiltStrength,
            Opt::HideLightningFlash,
            Opt::DarkMojangStudiosBackground,
            Opt::PanoramaSpeed,
            Opt::Sensitivity,
            Opt::InvertYMouse,
            Opt::MouseWheelSensitivity,
            Opt::DiscreteMouseScroll,
            Opt::Touchscreen,
            Opt::RawMouseInput,
            Opt::Cape,
            Opt::Jacket,
            Opt::LeftSleeve,
            Opt::RightSleeve,
            Opt::LeftPantsLeg,
            Opt::RightPantsLeg,
            Opt::Hat,
            Opt::MainHand,
            Opt::OperatorItemsTab,
            Opt::RealmsNotifications,
            Opt::AllowServerListing,
            Opt::Fov,
        ] {
            let (key, fallback) = caption_key(opt);
            let expected = map
                .get(key)
                .unwrap_or_else(|| panic!("clé absente du lang : {key}"));
            assert_eq!(&fallback, expected, "repli non conforme pour {key}");
        }
    }

    /// Toutes les options portées (sauf `FullscreenRes`, écrite à part en fin de
    /// fichier) ont une clé `options.txt` unique, présente une seule fois dans
    /// l'ordre d'écriture.
    #[test]
    fn cles_vanilla_uniques_et_completes() {
        let toutes = [
            Opt::MasterVol,
            Opt::MusicVol,
            Opt::RecordsVol,
            Opt::WeatherVol,
            Opt::BlocksVol,
            Opt::HostileVol,
            Opt::NeutralVol,
            Opt::PlayerVol,
            Opt::AmbientVol,
            Opt::VoiceVol,
            Opt::ShowSubtitles,
            Opt::DirectionalAudio,
            Opt::SoundDevice,
            Opt::BiomeBlend,
            Opt::Graphics,
            Opt::RenderDistance,
            Opt::PrioritizeChunks,
            Opt::SimulationDistance,
            Opt::SmoothLighting,
            Opt::MaxFramerate,
            Opt::VSync,
            Opt::ViewBobbing,
            Opt::ForceUnicodeFont,
            Opt::GuiScale,
            Opt::AttackIndicator,
            Opt::Brightness,
            Opt::Clouds,
            Opt::Fullscreen,
            Opt::Particles,
            Opt::Mipmaps,
            Opt::EntityShadows,
            Opt::ScreenEffectScale,
            Opt::EntityDistance,
            Opt::FovEffects,
            Opt::ShowAutosave,
            Opt::GlintSpeed,
            Opt::GlintStrength,
            Opt::ChatVisibility,
            Opt::ChatColors,
            Opt::ChatLinks,
            Opt::ChatLinksPrompt,
            Opt::ChatOpacity,
            Opt::TextBackgroundOpacity,
            Opt::ChatScale,
            Opt::ChatLineSpacing,
            Opt::ChatDelay,
            Opt::ChatWidth,
            Opt::ChatHeightFocused,
            Opt::ChatHeightUnfocused,
            Opt::Narrator,
            Opt::AutoSuggestions,
            Opt::HideMatchedNames,
            Opt::ReducedDebugInfo,
            Opt::OnlyShowSecureChat,
            Opt::HighContrast,
            Opt::AutoJump,
            Opt::BackgroundForChatOnly,
            Opt::NotificationDisplayTime,
            Opt::ToggleCrouch,
            Opt::ToggleSprint,
            Opt::DarknessEffectScale,
            Opt::DamageTiltStrength,
            Opt::HideLightningFlash,
            Opt::DarkMojangStudiosBackground,
            Opt::PanoramaSpeed,
            Opt::Sensitivity,
            Opt::InvertYMouse,
            Opt::MouseWheelSensitivity,
            Opt::DiscreteMouseScroll,
            Opt::Touchscreen,
            Opt::RawMouseInput,
            Opt::Cape,
            Opt::Jacket,
            Opt::LeftSleeve,
            Opt::RightSleeve,
            Opt::LeftPantsLeg,
            Opt::RightPantsLeg,
            Opt::Hat,
            Opt::MainHand,
            Opt::OperatorItemsTab,
            Opt::RealmsNotifications,
            Opt::AllowServerListing,
            Opt::Fov,
        ];
        let mut cles: Vec<&str> = Vec::new();
        let mut opts: Vec<Opt> = Vec::new();
        for e in WRITE_ORDER {
            if let VanillaEntry::Opt(o) = e {
                cles.push(vanilla_key(*o));
                opts.push(*o);
            }
        }
        assert_eq!(
            opts.len(),
            toutes.len(),
            "WRITE_ORDER ne couvre pas exactement les options portées"
        );
        for o in toutes {
            assert!(opts.contains(&o), "option absente de WRITE_ORDER : {o:?}");
        }
        cles.sort_unstable();
        let n = cles.len();
        cles.dedup();
        assert_eq!(cles.len(), n, "clé `options.txt` dupliquée");
        assert!(cles.iter().all(|k| !k.is_empty()));
        // La résolution plein écran est écrite à part, en dernier.
        assert_eq!(vanilla_key(Opt::FullscreenRes), "fullscreenResolution");
        assert!(!opts.contains(&Opt::FullscreenRes));
    }

    /// Ordre exact des transitions délicates d'`Options.processOptions`
    /// (Options.java 906-1011) : `lastServer`/`lang` avant `soundDevice`,
    /// `pauseOnLostFocus` entre `backgroundForChatOnly` et `chatHeightFocused`,
    /// `soundCategory_*`/`modelPart_*` après les binds.
    #[test]
    fn ordre_des_cles_conforme_a_la_source() {
        let cles: Vec<&str> = WRITE_ORDER
            .iter()
            .filter_map(|e| match e {
                VanillaEntry::Opt(o) => Some(vanilla_key(*o)),
                _ => None,
            })
            .collect();
        let idx = |k: &str| cles.iter().position(|x| *x == k).unwrap();
        assert_eq!(cles[0], "autoJump");
        assert!(idx("fov") < idx("screenEffectScale"));
        assert!(idx("biomeBlendRadius") < idx("renderClouds"));
        assert!(idx("renderClouds") < idx("soundDevice"));
        assert!(idx("backgroundForChatOnly") < idx("chatHeightFocused"));
        assert!(idx("panoramaScrollSpeed") < idx("soundCategory_master"));
        assert!(idx("soundCategory_voice") < idx("modelPart_cape"));
        assert_eq!(*cles.last().unwrap(), "modelPart_hat");
        // Extras intercalés comme en Vanilla.
        let mut ordre: Vec<&str> = Vec::new();
        for e in WRITE_ORDER {
            ordre.push(match e {
                VanillaEntry::Opt(o) => vanilla_key(*o),
                VanillaEntry::Lang => "lang",
                VanillaEntry::LastServer => "lastServer",
                VanillaEntry::ResourcePacks => "resourcePacks",
                VanillaEntry::IncompatibleResourcePacks => "incompatibleResourcePacks",
                VanillaEntry::HideServerAddress => "hideServerAddress",
                VanillaEntry::AdvancedItemTooltips => "advancedItemTooltips",
                VanillaEntry::PauseOnLostFocus => "pauseOnLostFocus",
                VanillaEntry::OverrideWidth => "overrideWidth",
                VanillaEntry::OverrideHeight => "overrideHeight",
                VanillaEntry::UseNativeTransport => "useNativeTransport",
                VanillaEntry::TutorialStep => "tutorialStep",
                VanillaEntry::GlDebugVerbosity => "glDebugVerbosity",
                VanillaEntry::SkipMultiplayerWarning => "skipMultiplayerWarning",
                VanillaEntry::SkipRealms32bitWarning => "skipRealms32bitWarning",
                VanillaEntry::JoinedFirstServer => "joinedFirstServer",
                VanillaEntry::HideBundleTutorial => "hideBundleTutorial",
                VanillaEntry::SyncChunkWrites => "syncChunkWrites",
                VanillaEntry::TelemetryOptInExtra => "telemetryOptInExtra",
                VanillaEntry::OnboardAccessibility => "onboardAccessibility",
                VanillaEntry::Binds => "key_*",
                VanillaEntry::FullscreenResolution => "fullscreenResolution",
            });
        }
        let pos = |k: &str| ordre.iter().position(|x| *x == k).unwrap();
        // `forceUnicodeFont` entre `entityShadows` et `discrete_mouse_scroll`.
        let e = |k: &str| ordre.iter().position(|x| *x == k).unwrap();
        assert_eq!(e("entityShadows") + 1, e("forceUnicodeFont"));
        assert_eq!(e("forceUnicodeFont") + 1, e("discrete_mouse_scroll"));
        // `resourcePacks`/`incompatibleResourcePacks` avant `lastServer`/`lang`.
        assert_eq!(e("renderClouds") + 1, e("resourcePacks"));
        assert_eq!(e("resourcePacks") + 1, e("incompatibleResourcePacks"));
        assert_eq!(e("incompatibleResourcePacks") + 1, e("lastServer"));
        assert_eq!(pos("lastServer") + 1, pos("lang"));
        assert_eq!(pos("lang") + 1, pos("soundDevice"));
        assert_eq!(e("backgroundForChatOnly") + 1, e("hideServerAddress"));
        assert_eq!(
            pos("hideServerAddress") + 1,
            pos("advancedItemTooltips")
        );
        assert_eq!(pos("advancedItemTooltips") + 1, pos("pauseOnLostFocus"));
        assert_eq!(pos("pauseOnLostFocus") + 1, pos("overrideWidth"));
        assert_eq!(pos("overrideWidth") + 1, pos("overrideHeight"));
        assert_eq!(pos("overrideHeight") + 1, pos("chatHeightFocused"));
        assert_eq!(e("mipmapLevels") + 1, e("useNativeTransport"));
        assert_eq!(pos("useNativeTransport") + 1, pos("mainHand"));
        assert_eq!(e("narrator") + 1, e("tutorialStep"));
        assert_eq!(pos("tutorialStep") + 1, pos("mouseWheelSensitivity"));
        assert_eq!(e("rawMouseInput") + 1, e("glDebugVerbosity"));
        assert_eq!(e("glDebugVerbosity") + 1, e("skipMultiplayerWarning"));
        assert_eq!(e("skipMultiplayerWarning") + 1, e("skipRealms32bitWarning"));
        assert_eq!(e("skipRealms32bitWarning") + 1, e("hideMatchedNames"));
        assert_eq!(e("hideMatchedNames") + 1, e("joinedFirstServer"));
        assert_eq!(e("joinedFirstServer") + 1, e("hideBundleTutorial"));
        assert_eq!(e("hideBundleTutorial") + 1, e("syncChunkWrites"));
        assert_eq!(e("syncChunkWrites") + 1, e("showAutosaveIndicator"));
        assert_eq!(e("panoramaScrollSpeed") + 1, e("telemetryOptInExtra"));
        assert_eq!(e("telemetryOptInExtra") + 1, e("onboardAccessibility"));
        assert_eq!(pos("onboardAccessibility") + 1, pos("key_*"));
        assert_eq!(pos("key_*") + 1, pos("soundCategory_master"));
        assert_eq!(pos("modelPart_hat") + 1, pos("fullscreenResolution"));
        assert_eq!(pos("fullscreenResolution"), ordre.len() - 1);
    }

    /// Chaque cycle a un codec `options.txt` (sauf la résolution plein écran,
    /// qui écrit un mode vidéo).
    #[test]
    fn codecs_des_cycles() {
        for o in [
            Opt::ShowSubtitles,
            Opt::DirectionalAudio,
            Opt::VSync,
            Opt::ViewBobbing,
            Opt::ForceUnicodeFont,
            Opt::SmoothLighting,
            Opt::EntityShadows,
            Opt::ShowAutosave,
            Opt::Fullscreen,
            Opt::ChatColors,
            Opt::ChatLinks,
            Opt::ChatLinksPrompt,
            Opt::AutoSuggestions,
            Opt::HideMatchedNames,
            Opt::ReducedDebugInfo,
            Opt::OnlyShowSecureChat,
            Opt::HighContrast,
            Opt::AutoJump,
            Opt::HideLightningFlash,
            Opt::DarkMojangStudiosBackground,
            Opt::InvertYMouse,
            Opt::DiscreteMouseScroll,
            Opt::Touchscreen,
            Opt::RawMouseInput,
            Opt::Cape,
            Opt::Jacket,
            Opt::LeftSleeve,
            Opt::RightSleeve,
            Opt::LeftPantsLeg,
            Opt::RightPantsLeg,
            Opt::Hat,
            Opt::OperatorItemsTab,
            Opt::RealmsNotifications,
            Opt::AllowServerListing,
            Opt::ToggleCrouch,
            Opt::ToggleSprint,
            Opt::BackgroundForChatOnly,
            Opt::Graphics,
            Opt::PrioritizeChunks,
            Opt::GuiScale,
            Opt::Particles,
            Opt::ChatVisibility,
            Opt::AttackIndicator,
            Opt::Narrator,
            Opt::Clouds,
            Opt::MainHand,
            Opt::SoundDevice,
        ] {
            assert!(cycle_codec(o).is_some(), "codec manquant : {o:?}");
        }
        assert!(cycle_codec(Opt::FullscreenRes).is_none());
        assert!(cycle_codec(Opt::RenderDistance).is_none());
        assert_eq!(
            cycle_codec(Opt::BackgroundForChatOnly),
            Some(CycleCodec::BoolChat)
        );
        assert_eq!(cycle_codec(Opt::Clouds), Some(CycleCodec::Cloud));
        assert_eq!(cycle_codec(Opt::MainHand), Some(CycleCodec::MainHand));
        assert_eq!(cycle_codec(Opt::SoundDevice), Some(CycleCodec::SoundDevice));
        assert_eq!(cycle_codec(Opt::GuiScale), Some(CycleCodec::Int));
        assert_eq!(cycle_codec(Opt::VSync), Some(CycleCodec::Bool));
        // Codecs entiers : seuls les `IntRange` Vanilla.
        assert!(is_int_codec(Opt::RenderDistance));
        assert!(is_int_codec(Opt::MaxFramerate));
        assert!(is_int_codec(Opt::BiomeBlend));
        assert!(!is_int_codec(Opt::MouseWheelSensitivity));
        assert!(!is_int_codec(Opt::ChatDelay));
        assert!(!is_int_codec(Opt::Brightness));
        assert!(!is_int_codec(Opt::Fov));
    }

    /// Défauts corrigés pour coller à Vanilla 1.20.1 (options non couvertes par
    /// les autres tests).
    #[test]
    fn defauts_vanilla_corriges() {
        assert_eq!(spec_default_num(Opt::BiomeBlend), 2.0);
        assert_eq!(spec_default_num(Opt::GlintSpeed), 0.5);
        assert_eq!(spec_default_num(Opt::GlintStrength), 0.75);
        assert_eq!(spec_default_num(Opt::ChatHeightUnfocused), 0.4375);
        assert_eq!(spec_default_idx(Opt::BackgroundForChatOnly), 0);
        assert_eq!(spec_default_idx(Opt::DiscreteMouseScroll), 0);
    }

    /// `Options.graphicsMode` (Options.java:169-202) : trois libellés
    /// Fast/Fancy/Fabulous!, index = `GraphicsStatus.getId()` (0..2), défaut
    /// **FANCY** et codec entier (`Codec.INT`).
    #[test]
    fn graphics_fast_fancy_fabulous_conforme_a_vanilla() {
        match spec(Opt::Graphics) {
            Spec::Cycle { labels, def } => {
                assert_eq!(labels, &["Fast", "Fancy", "Fabulous!"]);
                assert_eq!(def, 1, "défaut GraphicsStatus.FANCY");
            }
            _ => panic!("Graphics doit être un cycle"),
        }
        assert_eq!(vanilla_key(Opt::Graphics), "graphicsMode");
        assert_eq!(cycle_codec(Opt::Graphics), Some(CycleCodec::Int));
    }
}
