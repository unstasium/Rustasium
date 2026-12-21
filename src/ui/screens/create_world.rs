// ui/screens/create_world.rs — CreateWorldScreen (onglets Game / World / More).
//
// Porté de `CreateWorldScreen.java` (1.20.1) : barre d'onglets `TabNavigationBar`
// (`createWorld.tab.*.title`), contenus `GameTab` / `WorldTab` / `MoreTab` et
// pied de page `selectWorld.create` + `gui.cancel`. Tous les libellés viennent
// de `minecraft_data::lang` (repli en dur si les données sont absentes).
//
// **Widgets 1.20.1** : ce sont des `CycleButton` partout — « On/Off » pour
// Allow Cheats / Generate Structures / Bonus Chest —, **pas** des
// `Checkbox` (`gui/checkbox.png` n'est utilisé que par `WarningScreen` et
// `BackupConfirmScreen`, écrans hors CreateWorldScreen). `displayOnlyValue`
// n'est actif que pour les deux switches de `SwitchGrid` : leurs libellés sont
// des `StringWidget` séparés à gauche, le bouton 44×20 à droite.
//
// Layout (unités GUI) :
//   · tab bar : 0..24, largeur `min(400,width)−28` centrée, titres = 1/3 ;
//   · zone des onglets : de 24 au haut des boutons du pied (`height−28`) ;
//   · contenu aligné `FrameLayout.alignInRectangle(..., 0.5, 1/6)` ;
//   · GameTab 210×119, WorldTab 310×115, MoreTab 210×76 ;
//   · pied : 2 boutons 150×20 espacés de 10, centrés verticalement dans
//     `(0, height−36, width, 36)` → y = height−28.
//
// Cycle « World Type » : liste `normalPresetList` (tag NORMAL :
// normal/flat/large_biomes/amplified/single_biome_surface, cf. `saves::WORLD_TYPES`),
// libellé `generator.minecraft.*` via `CommonComponents.optionNameValue`
// (`options.generic_value`). Le type est poussé par l'App (voir `WORLD_TYPE`)
// car `gui.rs` appelle `draw_create_world` sans ce paramètre.
//
// Bouton « Customize » (`customizeTypeButton`, actif si `getPresetEditor() !=
// null`, donc superflat ou biome unique — `PresetEditor.EDITORS`) :
//   · superflat → `CreateFlatWorldScreen` / `PresetFlatWorldScreen`
//     (`flat_world.rs`) : copie de travail de `FlatLevelGeneratorSettings`,
//     suppression de couche, presets Vanilla, export `couches;biome` ;
//   · biome unique → `CreateBuffetWorldScreen` (`single_biome.rs`) : liste des
//     64 biomes du registre triés par nom localisé.
// « Done » applique au contexte de création (`WorldCreationUiState.
// updateDimensions`) ; « Cancel »/Échap n'applique rien ; changer de World Type
// réinitialise les personnalisations (`setWorldType` → dimensions du preset).
// Persistance : `WorldSave.flat_settings` (format JSON
// `FlatLevelGeneratorSettings`) et `WorldSave.single_biome` (clé `minecraft:…`).
// Écart documenté : `flat_settings` est appliqué à la génération native
// (`World::set_flat_layers`), tandis que `single_biome` est persisté mais le
// générateur Overworld utilise encore `MultiNoiseBiomeSource` (`FixedBiomeSource`
// non porté côté worldgen).
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::render::gui::GuiRenderer;
use crate::ui::screens::select_world::draw_edit_box_styled;
use crate::ui::{draw_button_labeled, hit, lang_or, option_value, WHITE};

/// Index du type de monde courant (`saves::WORLD_TYPES`), publié par l'App.
static WORLD_TYPE: AtomicUsize = AtomicUsize::new(0);

/// Publie le type de monde choisi (index `saves::WORLD_TYPES`) pour le dessin.
pub fn set_world_type_index(i: usize) {
    WORLD_TYPE.store(i, Ordering::Relaxed);
}

/// Type de monde courant (0 = normal par défaut).
pub fn world_type_index() -> usize {
    WORLD_TYPE.load(Ordering::Relaxed)
}

/// Libellé du bouton « World Type » (`optionNameValue(selectWorld.mapType, generator.*)`).
pub fn world_type_label(i: usize) -> String {
    option_value(
        &lang_or("selectWorld.mapType", "World Type"),
        crate::saves::world_type_name(i),
    )
}

/// `Mth.roundToward` local.
pub fn rtoward(v: i32, d: i32) -> i32 {
    if d <= 0 {
        v
    } else {
        v - v.rem_euclid(d)
    }
}

/// `WorldCreationUiState.SelectedGameMode` : 0 Survie, 1 Hardcore, 2 Créatif
/// (`getGameMode` renvoie DEBUG en mode debug, non accessible ici).
pub fn is_hardcore(game_mode: usize) -> bool {
    game_mode == 1
}

/// `WorldCreationUiState.getDifficulty()` : HARD en Hardcore.
pub fn effective_difficulty(game_mode: usize, difficulty: usize) -> usize {
    if is_hardcore(game_mode) {
        3
    } else {
        difficulty.min(3)
    }
}

/// `WorldCreationUiState.isAllowCheats()` : Hardcore force `false` (DEBUG force
/// `true`, inaccessible). Le défaut « non choisi » est Créatif = true — géré par
/// le clic (`click_worlds`) quand le mode de jeu change.
pub fn effective_allow_cheats(game_mode: usize, allow_cheats: bool) -> bool {
    !is_hardcore(game_mode) && allow_cheats
}

/// `WorldCreationUiState.isBonusChest()` : Hardcore force `false`.
pub fn effective_bonus_chest(game_mode: usize, bonus_chest: bool) -> bool {
    !is_hardcore(game_mode) && bonus_chest
}

/// `WorldCreationUiState.getPresetEditor()` : éditeurs pour FLAT et
/// SINGLE_BIOME_SURFACE (`PresetEditor.EDITORS`).
pub fn has_preset_editor(world_type: usize) -> bool {
    matches!(world_type, crate::saves::WORLD_TYPE_FLAT | 4)
}

/// `CycleButton.onOffBuilder` + `CommonComponents.OPTION_ON/OFF` → « ON »/« OFF ».
pub fn on_off_label(value: bool) -> String {
    if value {
        lang_or("options.on", "ON")
    } else {
        lang_or("options.off", "OFF")
    }
}

/// Nom de mode de jeu (`SelectedGameMode.displayName`, clés
/// `selectWorld.gameMode.*`).
pub fn game_mode_name(game_mode: usize) -> String {
    match game_mode.min(2) {
        1 => lang_or("selectWorld.gameMode.hardcore", "Hardcore"),
        2 => lang_or("selectWorld.gameMode.creative", "Creative"),
        _ => lang_or("selectWorld.gameMode.survival", "Survival"),
    }
}

/// Clé du tooltip de mode de jeu (`SelectedGameMode.info`).
pub fn game_mode_info_key(game_mode: usize) -> &'static str {
    match game_mode.min(2) {
        1 => "selectWorld.gameMode.hardcore.info",
        2 => "selectWorld.gameMode.creative.info",
        _ => "selectWorld.gameMode.survival.info",
    }
}

/// Nom de difficulté (`Difficulty.getDisplayName`).
pub fn difficulty_name(difficulty: usize) -> String {
    match difficulty.min(3) {
        0 => lang_or("options.difficulty.peaceful", "Peaceful"),
        1 => lang_or("options.difficulty.easy", "Easy"),
        3 => lang_or("options.difficulty.hard", "Hard"),
        _ => lang_or("options.difficulty.normal", "Normal"),
    }
}

/// Clé du tooltip de difficulté (`Difficulty.getInfo`).
pub fn difficulty_info_key(difficulty: usize) -> &'static str {
    match difficulty.min(3) {
        0 => "options.difficulty.peaceful.info",
        1 => "options.difficulty.easy.info",
        3 => "options.difficulty.hard.info",
        _ => "options.difficulty.normal.info",
    }
}

/// Layout de `CreateWorldScreen` : barre d'onglets (Game/World/More), contenu par
/// onglet (aligné 0.5 / 0.166667 dans la zone), et pied de page (36 px).
pub struct CreateWorldLayout {
    pub tabs: [[f32; 4]; 3],
    pub tab_sep_y: f32,
    pub footer_sep_y: f32,
    // Game
    pub name_label: [f32; 2],
    pub name: [f32; 4],
    pub game_mode: [f32; 4],
    pub difficulty: [f32; 4],
    pub allow_cheats: [f32; 4],
    // World
    pub world_type: [f32; 4],
    pub customize: [f32; 4],
    pub seed_label: [f32; 2],
    pub seed: [f32; 4],
    pub structures_label: [f32; 2],
    pub structures: [f32; 4],
    pub bonus_label: [f32; 2],
    pub bonus: [f32; 4],
    // More
    pub game_rules: [f32; 4],
    pub experiments: [f32; 4],
    pub data_packs: [f32; 4],
    // Footer
    pub create: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn create_world_layout(gw: f32, gh: f32, scale: f32) -> CreateWorldLayout {
    let width = gw as i32;
    let height = gh as i32;
    let r = |x: i32, y: i32, w: i32, h: i32| {
        [
            x as f32 * scale,
            y as f32 * scale,
            w as f32 * scale,
            h as f32 * scale,
        ]
    };

    // Barre d'onglets
    let i_tab = (400.min(width) - 28).max(1);
    let tab_w = rtoward(i_tab / 3, 2).max(2);
    let tabs_x = rtoward((width - i_tab) / 2, 2);
    let tabs = [
        r(tabs_x, 0, tab_w, 24),
        r(tabs_x + tab_w, 0, tab_w, 24),
        r(tabs_x + 2 * tab_w, 0, tab_w, 24),
    ];

    // Pied de page : 2 boutons 150 (spacing 10) centrés dans (0, height−36, width, 36)
    let gx = (width - 310) / 2;
    let gy = height - 28;
    let create = r(gx, gy, 150, 20);
    let cancel = r(gx + 160, gy, 150, 20);
    let footer_sep_y = rtoward(height - 36 - 2, 2) as f32 * scale;

    // Zone des onglets : de y=24 au haut du pied de page (`bottomButtons.getY()`)
    let area_top = 24;
    let area_h = (gy - area_top) as f32;
    let align_y = |lh: f32| area_top + (0.166_666_67 * (area_h - lh)) as i32;

    // Game tab : colonne 210, hauteur 119
    let gx2 = (width - 210) / 2;
    let gy2 = align_y(119.0);
    let name_label = [(gx2 + 1) as f32 * scale, gy2 as f32 * scale];
    let name = r(gx2 + 1, gy2 + 14, 208, 20);
    let game_mode = r(gx2, gy2 + 43, 210, 20);
    let difficulty = r(gx2, gy2 + 71, 210, 20);
    let allow_cheats = r(gx2, gy2 + 99, 210, 20);

    // World tab : largeur 310, hauteur 115
    let wx = (width - 310) / 2;
    let wy = align_y(115.0);
    let world_type = r(wx, wy, 150, 20);
    let customize = r(wx + 160, wy, 150, 20);
    let seed_label = [wx as f32 * scale, (wy + 28) as f32 * scale];
    let seed = r(wx + 1, wy + 42, 308, 20);
    // `SwitchGrid` : label `StringWidget` centré verticalement dans la rangée
    // de 20 px (`+5`), bouton On/Off 44×20 à droite (x = largeur − 44).
    let structures_label = [(wx + 1) as f32 * scale, (wy + 76) as f32 * scale];
    let structures = r(wx + 310 - 44, wy + 71, 44, 20);
    let bonus_label = [(wx + 1) as f32 * scale, (wy + 100) as f32 * scale];
    let bonus = r(wx + 310 - 44, wy + 95, 44, 20);

    // More tab : colonne 210, hauteur 76
    let mx = (width - 210) / 2;
    let my = align_y(76.0);
    let game_rules = r(mx, my, 210, 20);
    let experiments = r(mx, my + 28, 210, 20);
    let data_packs = r(mx, my + 56, 210, 20);

    CreateWorldLayout {
        tabs,
        tab_sep_y: 22.0 * scale,
        footer_sep_y,
        name_label,
        name,
        game_mode,
        difficulty,
        allow_cheats,
        world_type,
        customize,
        seed_label,
        seed,
        structures_label,
        structures,
        bonus_label,
        bonus,
        game_rules,
        experiments,
        data_packs,
        create,
        cancel,
    }
}

/// Dessine `CreateWorldScreen` (barre d'onglets + contenu de l'onglet actif + pied).
#[allow(clippy::too_many_arguments)]
pub fn draw_create_world(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &CreateWorldLayout,
    tab: usize,
    name: &str,
    seed: &str,
    game_mode: usize,
    difficulty: usize,
    allow_cheats: bool,
    structures: bool,
    bonus: bool,
    focus: u8,
    mouse: (f32, f32),
) {
    let (sw, sh) = gui.screen;
    // Fond dirt clair (`CreateWorldScreen.renderDirtBackground` : light_dirt
    // tuilée 32×32, sans assombrissement).
    gui.draw_tiled_fullscreen(
        "minecraft_textures_gui_light_dirt_background",
        32.0 * scale,
        WHITE,
    );
    // Barre d'onglets : fond noir + séparateur
    gui.draw_rect([0.0, 0.0, sw, 24.0 * scale], [0.0, 0.0, 0.0, 1.0]);
    gui.draw_region(
        "minecraft_textures_gui_header_separator",
        [0.0, l.tab_sep_y, sw, 2.0 * scale],
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
    );
    let labels = [
        lang_or("createWorld.tab.game.title", "Game"),
        lang_or("createWorld.tab.world.title", "World"),
        lang_or("createWorld.tab.more.title", "More"),
    ];
    for (k, rect) in l.tabs.iter().enumerate() {
        let hovered = hit(*rect, mouse.0, mouse.1);
        let selected = k == tab;
        // TabButton : sprite `tab_button.png` (130×24, bordures 2×2), 4 états
        let ty = if selected && hovered {
            24.0
        } else if selected {
            0.0
        } else if hovered {
            72.0
        } else {
            48.0
        };
        gui.draw_nine_sliced(
            "minecraft_textures_gui_tab_button",
            *rect,
            0.0,
            ty,
            130.0,
            24.0,
            2.0,
            2.0,
            scale,
            WHITE,
        );
        // Texte : y + (sélectionné ? 0 : 3), centré
        let top_off = if selected { 0.0 } else { 3.0 * scale };
        let hg = (rect[3] - top_off) / scale;
        let text_y = rect[1] + top_off + (((hg - 9.0) / 2.0).floor() + 1.0) * scale;
        let tw = gui.text_width(labels[k].as_str(), scale);
        gui.draw_text(
            labels[k].as_str(),
            rect[0] + (rect[2] - tw) / 2.0,
            text_y,
            scale,
            WHITE,
        );
        // Soulignement de l'onglet sélectionné
        if selected {
            let uw = tw.min(rect[2] - 4.0 * scale);
            let ux = rect[0] + (rect[2] - uw) / 2.0;
            let uy = rect[1] + rect[3] - 2.0 * scale;
            gui.draw_rect([ux, uy, uw, scale], WHITE);
        }
    }

    let hardcore = is_hardcore(game_mode);
    // Infobulle Vanilla (`Tooltip` des widgets), dessinée au-dessus de tout.
    let mut tip: Option<String> = None;

    // CycleButton : `CommonComponents.optionNameValue` = « Libellé: Valeur ».
    match tab {
        0 => {
            // GameTab
            gui.draw_text(
                &lang_or("selectWorld.enterName", "World Name"),
                l.name_label[0],
                l.name_label[1],
                scale,
                WHITE,
            );
            // `EditBox` du nom : pas de `setHint`, valeur par défaut « New World ».
            draw_edit_box_styled(gui, scale, l.name, name, "", focus == 1, [1.0; 4]);
            let gm_label = option_value(
                &lang_or("selectWorld.gameMode", "Game Mode"),
                &game_mode_name(game_mode),
            );
            let gm_hover = hit(l.game_mode, mouse.0, mouse.1);
            draw_button_labeled(gui, l.game_mode, &gm_label, gm_hover, false, scale);
            if gm_hover {
                tip = Some(lang_or(game_mode_info_key(game_mode), ""));
            }
            // Difficulté : HARD (et bouton grisé) en Hardcore.
            let diff = effective_difficulty(game_mode, difficulty);
            let diff_label = option_value(
                &lang_or("options.difficulty", "Difficulty"),
                &difficulty_name(diff),
            );
            let diff_hover = hit(l.difficulty, mouse.0, mouse.1);
            draw_button_labeled(gui, l.difficulty, &diff_label, diff_hover, hardcore, scale);
            if diff_hover {
                tip = Some(lang_or(difficulty_info_key(diff), ""));
            }
            // Allow Cheats : CycleButton on/off 210×20, grisé en Hardcore.
            let cheats = effective_allow_cheats(game_mode, allow_cheats);
            let cheats_label = option_value(
                &lang_or("selectWorld.allowCommands", "Allow Cheats"),
                &on_off_label(cheats),
            );
            let cheats_hover = hit(l.allow_cheats, mouse.0, mouse.1);
            draw_button_labeled(
                gui,
                l.allow_cheats,
                &cheats_label,
                cheats_hover,
                hardcore,
                scale,
            );
            if cheats_hover {
                tip = Some(lang_or(
                    "selectWorld.allowCommands.info",
                    "Cheats can be enabled later by opening the world to LAN.",
                ));
            }
        }
        1 => {
            // WorldTab
            let wt = world_type_index();
            let type_label = world_type_label(wt);
            let type_hover = hit(l.world_type, mouse.0, mouse.1);
            draw_button_labeled(gui, l.world_type, &type_label, type_hover, false, scale);
            if type_hover && wt == 3 {
                // `AMPLIFIED_HELP_TEXT`
                tip = Some(lang_or(
                    "generator.minecraft.amplified.info",
                    "Warning: This world type can be very demanding on your computer!",
                ));
            }
            // `customizeTypeButton` : actif si un `PresetEditor` existe
            // (superflat / single biome) — ouvre `CreateFlatWorldScreen`
            // (`flat_world`) ou `CreateBuffetWorldScreen` (`single_biome`).
            let customize = lang_or("selectWorld.customizeType", "Customize");
            draw_button_labeled(
                gui,
                l.customize,
                &customize,
                hit(l.customize, mouse.0, mouse.1),
                !has_preset_editor(wt),
                scale,
            );
            gui.draw_text(
                &lang_or("selectWorld.enterSeed", "Seed for the world generator"),
                l.seed_label[0],
                l.seed_label[1],
                scale,
                WHITE,
            );
            // `SEED_EMPTY_HINT` = `selectWorld.seedInfo` en DARK_GRAY (0x404040).
            let seed_hint = if seed.is_empty() {
                lang_or("selectWorld.seedInfo", "Leave blank for a random seed")
            } else {
                String::new()
            };
            draw_edit_box_styled(
                gui,
                scale,
                l.seed,
                seed,
                &seed_hint,
                focus == 2,
                [64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 1.0],
            );
            // SwitchGrid : label à gauche, CycleButton On/Off 44×20 à droite.
            gui.draw_text(
                &lang_or("selectWorld.mapFeatures", "Generate Structures"),
                l.structures_label[0],
                l.structures_label[1],
                scale,
                WHITE,
            );
            let struct_hover = hit(l.structures, mouse.0, mouse.1);
            draw_button_labeled(
                gui,
                l.structures,
                &on_off_label(structures),
                struct_hover,
                false,
                scale,
            );
            if struct_hover {
                tip = Some(lang_or(
                    "selectWorld.mapFeatures.info",
                    "Entities such as villages and temples can be generated.",
                ));
            }
            gui.draw_text(
                &lang_or("selectWorld.bonusItems", "Bonus Chest"),
                l.bonus_label[0],
                l.bonus_label[1],
                scale,
                WHITE,
            );
            draw_button_labeled(
                gui,
                l.bonus,
                &on_off_label(effective_bonus_chest(game_mode, bonus)),
                hit(l.bonus, mouse.0, mouse.1),
                hardcore,
                scale,
            );
        }
        _ => {
            // MoreTab
            draw_button_labeled(
                gui,
                l.game_rules,
                &lang_or("selectWorld.gameRules", "Game Rules"),
                hit(l.game_rules, mouse.0, mouse.1),
                false,
                scale,
            );
            draw_button_labeled(
                gui,
                l.experiments,
                &lang_or("selectWorld.experiments", "Experiments"),
                hit(l.experiments, mouse.0, mouse.1),
                false,
                scale,
            );
            draw_button_labeled(
                gui,
                l.data_packs,
                &lang_or("selectWorld.dataPacks", "Data Packs"),
                hit(l.data_packs, mouse.0, mouse.1),
                false,
                scale,
            );
        }
    }

    // Séparateur + pied de page
    gui.draw_region(
        "minecraft_textures_gui_footer_separator",
        [0.0, l.footer_sep_y, sw, 2.0 * scale],
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
    );
    draw_button_labeled(
        gui,
        l.create,
        &lang_or("selectWorld.create", "Create New World"),
        hit(l.create, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &lang_or("gui.cancel", "Cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );

    // `GuiGraphics.renderTooltip` est appelé après le rendu des widgets.
    if let Some(text) = tip.filter(|s| !s.is_empty()) {
        crate::ui::tooltip::draw_plain(gui, scale, mouse, &[text]);
    }
    let _ = sh;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le libellé du cycle suit `options.generic_value` et les clés
    /// `generator.minecraft.*` (vérifié avec language.json si présent).
    #[test]
    fn world_type_cycle_labels() {
        assert_eq!(crate::saves::WORLD_TYPES.len(), 5);
        let normal = world_type_label(0);
        let flat = world_type_label(crate::saves::WORLD_TYPE_FLAT);
        if crate::minecraft_data::init() {
            assert_eq!(normal, "World Type: Default");
            assert_eq!(flat, "World Type: Superflat");
            assert_eq!(world_type_label(2), "World Type: Large Biomes");
            assert_eq!(world_type_label(3), "World Type: AMPLIFIED");
            assert_eq!(world_type_label(4), "World Type: Single Biome");
        } else {
            assert!(normal.starts_with("World Type"));
            assert!(flat.contains("Superflat"));
        }
        // Le cycle revient au début après single_biome_surface.
        let mut i = 0;
        for _ in 0..crate::saves::WORLD_TYPES.len() {
            i = (i + 1) % crate::saves::WORLD_TYPES.len();
        }
        assert_eq!(i, 0);
        set_world_type_index(3);
        assert_eq!(world_type_index(), 3);
        set_world_type_index(0);
    }

    /// `WorldCreationUiState` : Hardcore force difficulté Hard, cheats off,
    /// bonus chest off ; seuls flat/single biome ont un `PresetEditor`.
    #[test]
    fn creation_ui_state_derived_values() {
        assert!(!is_hardcore(0));
        assert!(is_hardcore(1));
        assert!(!is_hardcore(2));
        assert_eq!(effective_difficulty(0, 1), 1);
        assert_eq!(effective_difficulty(1, 0), 3, "Hardcore → HARD");
        assert!(!effective_allow_cheats(1, true), "Hardcore → cheats off");
        assert!(effective_allow_cheats(0, true));
        assert!(!effective_bonus_chest(1, true), "Hardcore → bonus off");
        assert!(effective_bonus_chest(0, true));
        assert!(has_preset_editor(crate::saves::WORLD_TYPE_FLAT));
        assert!(has_preset_editor(4));
        assert!(!has_preset_editor(0));
        assert!(!has_preset_editor(2));
        assert!(!has_preset_editor(3));
    }

    /// SwitchGrid : libellés à `row + 5` (StringWidget 9 px centré dans 20),
    /// boutons On/Off à droite (`largeur − 44`), libellés GameTab de 210 px.
    #[test]
    fn switch_grid_and_content_offsets() {
        let l = create_world_layout(640.0, 360.0, 1.0);
        // WorldTab : wy = 24 + (int)((308−115)/6) = 56.
        assert_eq!(l.structures, [431.0, 127.0, 44.0, 20.0]);
        assert_eq!(l.structures_label, [166.0, 132.0]);
        assert_eq!(l.bonus, [431.0, 151.0, 44.0, 20.0]);
        assert_eq!(l.bonus_label, [166.0, 156.0]);
        // « ON »/« OFF » viennent de `options.on/off`.
        if crate::minecraft_data::init() {
            assert_eq!(on_off_label(true), "ON");
            assert_eq!(on_off_label(false), "OFF");
            assert_eq!(game_mode_name(0), "Survival");
            assert_eq!(game_mode_name(1), "Hardcore");
            assert_eq!(difficulty_name(3), "Hard");
        }
    }
}
