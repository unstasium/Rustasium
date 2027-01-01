// app/settings.rs - application des options, capture / liberation de la souris.
//
// ─── Options réellement appliquées (option → effet) ─────────────────────────
//  * Volumes (MasterVol…VoiceVol) → `AudioEngine::apply_options` (`src/audio.rs`) :
//    chaque son reçoit `gain × volume(catégorie) × volume(maître)` ; les sons de
//    blocs (pas/casse/pose) utilisent `soundCategory.block`.
//  * Sensitivity → `player.camera.settings.sensitivity` (0..1 → degrés/pixel).
//  * InvertYMouse → `player.camera.settings.invert_y` (axe vertical inversé dans
//    `Camera::apply_mouse_delta`, `src/physics/player.rs`).
//  * Fov → `player.camera.settings.fov_base` (via session.rs et le slider).
//  * RenderDistance → `world.render_distance` + `App::render_distance`.
//  * GuiScale → `menu::set_forced_gui_scale`.
//  * Fullscreen → `window.set_fullscreen` (Borderless).
//  * VSync → `render::init::apply_vsync` (Fifo si ON, sinon le mode sans VSync
//    retenu au démarrage ; reconfigure la surface au changement seulement).
//  * FullscreenRes → liste réelle des modes du moniteur (`refresh_video_modes`)
//    dans le cycle « Fullscreen Resolution » ; la sélection est mémorisée mais
//    n'applique pas encore de mode exclusif à la fenêtre.
//  * Graphics → `ItemBlockRenderTypes.setFancy(Minecraft.useFancyGraphics())`
//    (`LevelRenderer.allChanged`) : Fancy/Fabulous = feuilles `cutout_mipped`,
//    Fast = `solid` (cf. `world::mesher::set_fancy_graphics`) ; le popup
//    d'avertissement « Fabulous! » reste câblé (`open_graphics_warning` +
//    `click_misc.rs`/`keyboard.rs` qui reviennent à Fancy).
//  * BiomeBlend → `world::mesher::set_biome_blend_radius` (`Options.
//    biomeBlendRadius`, 0..7) : rayon du mélange (2r+1)² des couleurs de
//    biome (`ClientLevel.calculateBlockTint`) ; un changement remaile les
//    sections, comme `levelRenderer.allChanged()` dans le callback Vanilla.
//  * EntityShadows → `Renderer::set_entity_shadows_enabled` : lorsque désactivée,
//    aucune ombre portée d'entité n'est construite ni dessinée
//    (`EntityRenderDispatcher.render` : `options.entityShadows().get()`).
//
// ─── Options stockées sans effet (différées, aucune cible moteur actuelle) ───
//  * Audio : MusicVol/RecordsVol/WeatherVol/HostileVol/NeutralVol/PlayerVol/
//    AmbientVol/VoiceVol sont appliqués aux catégories correspondantes, mais
//    aucun son de ces catégories n'existe encore ; ShowSubtitles, DirectionalAudio,
//    SoundDevice (aucun périphérique listé).
//  * Video : PrioritizeChunks, SimulationDistance, SmoothLighting,
//    MaxFramerate, ViewBobbing, AttackIndicator, Brightness, Clouds, Particles,
//    Mipmaps, ScreenEffectScale, EntityDistance, FovEffects,
//    ShowAutosave, GlintSpeed, GlintStrength.
//  * Chat : visibilité/couleurs/liens/opacité/échelle/largeur/hauteurs/délai,
//    Narrator (pas de synthèse vocale), suggestions, HideMatchedNames,
//    ReducedDebugInfo, OnlyShowSecureChat.
//  * Accessibilité : HighContrast (grisé, pack `high_contrast` absent), AutoJump,
//    TextBackground/BackgroundForChatOnly, NotificationDisplayTime,
//    ToggleCrouch/ToggleSprint (labels seulement), DarknessEffectScale,
//    DamageTiltStrength, HideLightningFlash, DarkMojangStudiosBackground,
//    PanoramaSpeed.
//  * Souris : MouseWheelSensitivity, DiscreteMouseScroll, Touchscreen,
//    RawMouseInput.
//  * Skin : Cape…Hat appliqués au modèle du joueur (parties externes + manche
//    1ʳᵉ personne, aperçu d'inventaire) ; MainHand reste sans effet (pas de
//    main secondaire rendue en 1ʳᵉ personne, écart documenté).
//  * Divers : OperatorItemsTab, RealmsNotifications, AllowServerListing.
//
// Persistance : `OptionsState` lit/écrit `options.txt` (racine du jeu, format
// Vanilla 1.20.1). Le chargement se fait une fois (`ensure_loaded`) et l'écriture
// est débouncée (`save_if_dirty`, 1 s après la dernière modification) ; le
// `Drop` d'`OptionsState` écrit les modifications en attente à la fermeture.
// Ces appels sont conditionnés à la présence de la fenêtre : les tests
// (`window: None`) gardent un état purement en mémoire.
use crate::*;

impl App {
    /// Charge `hotbar.nbt` depuis le dossier d'`options.txt` (une seule fois),
    /// comme `Minecraft.getHotbarManager().get(i)` lit `hotbar.nbt` à côté
    /// d'`options.txt`. Sans effet si déjà chargé ou hors fichier.
    pub fn ensure_creative_hotbars_loaded(&mut self) {
        if !self.creative_hotbars.is_loaded() {
            let path = self
                .opts
                .options_path()
                .with_file_name(crate::container::creative_hotbars::HOTBAR_FILE);
            self.creative_hotbars.load_from(path);
        }
    }

    /// Applique les options des menus au moteur (souris, rendu, GUI, plein écran).
    pub fn apply_options(&mut self) {
        // Persistance `options.txt` (une seule fois pour le chargement ; écriture
        // débouncée sur changement). Sans fenêtre (tests), rien n'est touché.
        if self.window.is_some() {
            self.opts.ensure_loaded();
            // Applique la langue persistée (`options.txt`) au runtime ; no-op si
            // c'est déjà la langue active.
            crate::minecraft_data::set_locale(self.opts.language());
            self.opts.save_if_dirty();
            self.ensure_creative_hotbars_loaded();
        }
        // `Options.advancedItemTooltips` → drapeau lu par le rendu des
        // tooltips (`ui::tooltip::item_lines`), basculé par `F3+H`.
        crate::ui::tooltip::set_advanced_tooltips(self.opts.advanced_item_tooltips());
        // Liste des mondes filtrée (pour l'écran Singleplayer).
        self.world_entries = self.filtered_saves();
        // Liste des serveurs (pour l'écran Multiplayer).
        self.server_entries = self
            .servers
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.name.clone(), s.info()))
            .collect();
        // Graphics (Fast/Fancy/Fabulous) : état fancy du routeur de couche des
        // feuilles, comme `ItemBlockRenderTypes.setFancy` dans `allChanged`.
        self.apply_graphics_mode();
        // Skin Customization (`Options.modelPart_*`) : parties externes du skin
        // visibles ou masquées (chapeau, veste, manches, pantalons), lues par le
        // maillage du joueur 1ʳᵉ/3ᵉ personne et l'aperçu d'inventaire. Le
        // modèle reste `wide` (skin par défaut `wide/steve.png`).
        let mut skin = crate::render::models::PlayerSkinConfig::default();
        for (opt, part) in [
            (options::Opt::Cape, crate::render::models::PLAYER_PART_CAPE),
            (options::Opt::Jacket, crate::render::models::PLAYER_PART_JACKET),
            (options::Opt::LeftSleeve, crate::render::models::PLAYER_PART_LEFT_SLEEVE),
            (options::Opt::RightSleeve, crate::render::models::PLAYER_PART_RIGHT_SLEEVE),
            (options::Opt::LeftPantsLeg, crate::render::models::PLAYER_PART_LEFT_PANTS),
            (options::Opt::RightPantsLeg, crate::render::models::PLAYER_PART_RIGHT_PANTS),
            (options::Opt::Hat, crate::render::models::PLAYER_PART_HAT),
        ] {
            skin.set_part(part, self.opts.index(opt) == 1);
        }
        crate::render::models::set_player_skin_config(skin);
        // BiomeBlend (`Options.biomeBlendRadius`, 0..7) : rayon du mélange des
        // couleurs de biome ; `levelRenderer.allChanged()` si la valeur change.
        self.apply_biome_blend_radius();
        // Sensibilité souris (0..1 → degrés/pixel ; 0.5 → 0.15) et inversion Y.
        let sens = 0.30 * self.opts.get(options::Opt::Sensitivity) as f32;
        if let Some(p) = &mut self.player {
            p.camera.settings.sensitivity = sens.max(0.01);
            p.camera.settings.invert_y = self.opts.index(options::Opt::InvertYMouse) == 1;
        }
        // Volumes audio (10 catégories `soundCategory.*`).
        if let Some(a) = &mut self.audio {
            a.apply_options(&self.opts);
        }
        // Distance de rendu (2..=32, comme le curseur Vanilla 1.20.1
        // `options_spec::Opt::RenderDistance`).
        let rd = self.opts.render_distance().clamp(2, 32);
        if rd != self.render_distance {
            self.render_distance = rd;
            if let Ok(mut w) = self.world.lock() {
                w.render_distance = rd;
                w.stream_margin = if w.java_world.is_some() {
                    0
                } else {
                    crate::world::streaming::preload_margin(rd)
                };
            }
        }
        // Échelle GUI (0 = Auto).
        menu::set_forced_gui_scale(self.opts.index(options::Opt::GuiScale) as u32);
        // VSync : Fifo si ON, sinon le mode sans VSync retenu au démarrage
        // (`render::init::apply_vsync` ne reconfigure la surface qu'au changement).
        let vsync = self.opts.index(options::Opt::VSync) == 1;
        if let Some(r) = &mut self.renderer {
            crate::render::init::apply_vsync(r, vsync);
            r.set_entity_shadows_enabled(
                self.opts.index(options::Opt::EntityShadows) == 1,
            );
            // `Brightness` (gamma 0..1) → lightmap `LightTexture`.
            r.set_brightness(self.opts.get(options::Opt::Brightness) as f32);
            // Reflet d'enchantement (`GlintSpeed`/`GlintStrength` Vanilla).
            r.set_glint_speed(self.opts.get(options::Opt::GlintSpeed) as f32);
            r.set_glint_strength(self.opts.get(options::Opt::GlintStrength) as f32);
        }
        // Fullscreen Resolution : remplit la liste des modes une première fois
        // (elle est rafraîchie à l'ouverture de l'écran Video).
        if !self.opts.video_modes_loaded() {
            self.refresh_video_modes();
        }
        // Plein écran (bascule seulement au changement).
        let fs = self.opts.index(options::Opt::Fullscreen) == 1;
        if fs != self.last_fullscreen {
            self.last_fullscreen = fs;
            if let Some(window) = &self.window {
                window.set_fullscreen(if fs {
                    Some(winit::window::Fullscreen::Borderless(None))
                } else {
                    None
                });
            }
        }
    }

    /// `Minecraft.useFancyGraphics()` (1.20.1) : `GraphicsStatus.getId() >= 1`,
    /// donc Fancy **et** Fabulous activent le rendu fancy ; Fast seul le coupe.
    pub fn graphics_is_fancy(&self) -> bool {
        self.opts.index(options::Opt::Graphics) >= 1
    }

    /// Applique `Options.graphicsMode` au routeur de couches du mesher.
    ///
    /// Vanilla : `LevelRenderer.allChanged` appelle
    /// `ItemBlockRenderTypes.setFancy(Minecraft.useFancyGraphics())` puis
    /// reconstruit tous les chunks. Ici, seules les sections déjà maillées sont
    /// marquées sales ; les sections jamais maillées prendront le nouvel état
    /// au premier maillage.
    fn apply_graphics_mode(&mut self) {
        let fancy = self.graphics_is_fancy();
        if crate::world::mesher::fancy_graphics() == fancy {
            return;
        }
        crate::world::mesher::set_fancy_graphics(fancy);
        let Ok(mut world) = self.world.lock() else {
            return;
        };
        let keys: Vec<_> = world.chunks.keys().copied().collect();
        for key in keys {
            world.prepare_changed_sections(key);
        }
    }

    /// Applique `Options.biomeBlendRadius` au mesher (rayon 0..7 de
    /// `ClientLevel.calculateBlockTint`).
    ///
    /// Vanilla : le callback de l'`OptionInstance` appelle
    /// `Minecraft.getInstance().levelRenderer.allChanged()`. Ici, seules les
    /// sections déjà maillées sont marquées sales ; les sections jamais maillées
    /// prendront le nouveau rayon au premier maillage.
    fn apply_biome_blend_radius(&mut self) {
        let radius = (self.opts.get(options::Opt::BiomeBlend).round() as i32)
            .clamp(0, crate::world::mesher::biome_color::MAX_BIOME_BLEND_RADIUS);
        if crate::world::mesher::biome_blend_radius() == radius {
            return;
        }
        crate::world::mesher::set_biome_blend_radius(radius);
        let Ok(mut world) = self.world.lock() else {
            return;
        };
        let keys: Vec<_> = world.chunks.keys().copied().collect();
        for key in keys {
            world.prepare_changed_sections(key);
        }
    }

    /// Relit les modes vidéo du moniteur courant pour « Fullscreen Resolution »
    /// (Vanilla `VideoSettingsScreen.init` : `monitor.getMode(i).toString()`).
    pub fn refresh_video_modes(&mut self) {
        let Some(window) = &self.window else { return };
        let Some(monitor) = window.current_monitor() else {
            return;
        };
        let modes = monitor
            .video_modes()
            .map(|m| {
                format!(
                    "{}x{}@{} ({}bit)",
                    m.size().width,
                    m.size().height,
                    m.refresh_rate_millihertz() / 1000,
                    m.bit_depth()
                )
            })
            .collect();
        self.opts.set_video_modes(modes);
    }

    pub fn grab_mouse(&mut self) {
        if std::env::var("MC_NO_GRAB").is_ok() {
            if let Some(window) = &self.window {
                let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
            self.mouse_grabbed = false;
            return;
        }
        if let Some(window) = &self.window {
            window.set_cursor_visible(false);
            // Locked = souris totalement verrouillée (idéal FPS) ; sinon Confined
            if window
                .set_cursor_grab(winit::window::CursorGrabMode::Locked)
                .is_err()
            {
                let _ = window.set_cursor_grab(winit::window::CursorGrabMode::Confined);
            }
            self.mouse_grabbed = true;
        }
    }

    pub fn release_mouse(&mut self) {
        if let Some(window) = &self.window {
            window.set_cursor_visible(true);
            let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
            self.mouse_grabbed = false;
        }
    }
}

impl App {
    /// Termine l'écran de premier lancement (écrit le marqueur `./onboarding_done`).
    pub fn finish_onboarding(&mut self) {
        self.onboarding_done = true;
        let _ = std::fs::write("./onboarding_done", "1");
        self.game_state = GameState::MainMenu;
    }
}

impl App {
    /// Avertissement Vanilla quand on choisit « Graphics: Fabulous! » (PopupScreen).
    pub fn open_graphics_warning(&mut self) {
        let tr = |k: &str, d: &str| {
            let s = crate::minecraft_data::lang(k);
            if s.is_empty() {
                d.to_string()
            } else {
                s.to_string()
            }
        };
        self.popup_title = tr(
            "options.graphics.warning.title",
            "Graphics Device Unsupported",
        );
        // `options.graphics.warning.message` a deux `%s` : le mode graphique
        // courant puis « Fabulous! » (VideoSettingsScreen.WARNING_MESSAGE).
        let current = graphics_mode_label(self.opts.index(options::Opt::Graphics));
        let msg = tr(
            "options.graphics.warning.message",
            "Your graphics device is detected as unsupported for the %s graphics option.\n\nYou may ignore this and continue, however support will not be provided for your device if you choose to use %s graphics.",
        );
        self.popup_lines = vec![substitute_two_args(&msg, current, graphics_mode_label(2))];
        self.popup_b1 = tr(
            "options.graphics.warning.accept",
            "Continue Without Support",
        );
        self.popup_b2 = tr("options.graphics.warning.cancel", "Take Me Back");
        self.popup_prev = GameState::OptionsSub;
        self.game_state = GameState::Popup;
    }
}

/// Libellé du mode graphique (`options.graphics.{fast,fancy,fabulous}`).
fn graphics_mode_label(index: usize) -> &'static str {
    let (key, fallback) = match index {
        0 => ("options.graphics.fast", "Fast"),
        1 => ("options.graphics.fancy", "Fancy"),
        _ => ("options.graphics.fabulous", "Fabulous!"),
    };
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Remplace successivement les deux `%s` d'un message Vanilla
/// (`Component.translatable` avec deux arguments).
fn substitute_two_args(msg: &str, a: &str, b: &str) -> String {
    msg.replacen("%s", a, 1).replacen("%s", b, 1)
}

/// Ouvre une URL dans le navigateur du système (best-effort, non bloquant).
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// Commandes candidates de copie dans le presse-papiers, dans l'ordre
/// d'essai (Wayland, X11, macOS). Chaque entrée est `(programme, arguments)`.
/// Aucun crate presse-papiers n'est lié au moteur : `ConfirmLinkScreen.copyToClipboard`
/// tente ces utilitaires système (best-effort, comme `open_url` avec `xdg-open`).
pub fn clipboard_write_commands() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
        ("pbcopy", &[]),
    ]
}

/// Copie `text` dans le presse-papiers système (best-effort : essaie les
/// utilitaires disponibles, ignore les échecs sans bloquer le jeu).
pub fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for (program, args) in clipboard_write_commands() {
        let Ok(mut child) = Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
        return;
    }
}

impl App {
    /// Ouvre un message d'information (PopupScreen à un seul bouton).
    pub fn open_message(&mut self, title: &str, message: &str) {
        self.popup_title = title.to_string();
        self.popup_lines = vec![message.to_string()];
        self.popup_b1 = "OK".to_string();
        self.popup_b2 = String::new();
        self.popup_prev = self.game_state;
        self.game_state = GameState::Popup;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les deux `%s` de `options.graphics.warning.message` sont substitués
    /// (mode courant puis « Fabulous! ») — plus aucun `%s` dans le popup.
    #[test]
    fn substitution_des_deux_pourcents_s() {
        let msg = "unsupported for the %s graphics option... use %s graphics.";
        let out = substitute_two_args(msg, "Fabulous!", "Fabulous!");
        assert_eq!(
            out,
            "unsupported for the Fabulous! graphics option... use Fabulous! graphics."
        );
        assert!(!out.contains("%s"));

        let fallback = "Your graphics device is detected as unsupported for the %s graphics option.\n\nYou may ignore this and continue, however support will not be provided for your device if you choose to use %s graphics.";
        let out = substitute_two_args(fallback, "Fancy", "Fabulous!");
        assert!(out.contains("for the Fancy graphics option"));
        assert!(out.contains("use Fabulous! graphics"));
        assert!(!out.contains("%s"));
    }

    /// Sans fenêtre (tests), `apply_options` n'active pas la persistance :
    /// l'état reste en mémoire et aucun `options.txt` n'est lu ni écrit.
    #[test]
    fn pas_de_persistance_sans_fenetre() {
        let mut app = App::new();
        app.audio = None;
        app.apply_options();
        assert!(!app.opts.is_loaded(), "pas de chargement sans fenêtre");
        assert!(!app.opts.is_dirty(), "pas d'écriture sans fenêtre");
    }

    /// `Minecraft.useFancyGraphics()` : Fast (0) = false, Fancy (1) et
    /// Fabulous! (2) = true (`GraphicsStatus.getId() >= FANCY`).
    #[test]
    fn graphics_fancy_suit_le_mode_vanilla() {
        let mut app = App::new();
        app.audio = None;
        for (index, attendu) in [(0usize, false), (1, true), (2, true)] {
            app.opts.set_index(options::Opt::Graphics, index);
            assert_eq!(
                app.graphics_is_fancy(),
                attendu,
                "GraphicsStatus {index} : useFancyGraphics()"
            );
        }
    }

    /// La distance de rendu suit le curseur Vanilla 1.20.1 (2..=32).
    #[test]
    fn render_distance_is_clamped_to_vanilla_range() {
        let mut app = App::new();
        app.audio = None;
        app.opts.set(options::Opt::RenderDistance, 128.0);
        app.apply_options();
        assert_eq!(app.render_distance, 32, "plafond Vanilla 32");
        assert_eq!(
            app.world.lock().unwrap().render_distance,
            32,
            "le monde actif reçoit aussi 32"
        );

        app.opts.set(options::Opt::RenderDistance, 1.0);
        app.apply_options();
        assert_eq!(app.render_distance, 2, "minimum Vanilla 2");
        assert_eq!(app.world.lock().unwrap().render_distance, 2);
    }
}
