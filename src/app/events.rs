// app/events.rs - ApplicationHandler : evenements de fenetre / appareil.
use crate::*;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cgmath::Point3;

use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{KeyCode, PhysicalKey},
    window::WindowAttributes,
};

/// Intervalle minimal entre deux frames pour une limite `maxFps`.
/// Vanilla (`Options.UNLIMITED_FRAMERATE_CUTOFF = 260`) : 260 = « Unlimited » ;
/// toute valeur < 260 limite le rendu (`RenderSystem.limitDisplayFPS`).
pub(crate) fn framerate_interval(limit: i32) -> Option<std::time::Duration> {
    if limit <= 0 || limit >= 260 {
        None
    } else {
        Some(std::time::Duration::from_secs_f64(1.0 / limit as f64))
    }
}

/// Icône de fenêtre officielle du projet (NOTRE image, pas un asset Mojang),
/// chargée en RGBA. `None` si le fichier est absent ou illisible : on garde
/// alors l'icône par défaut, sans erreur.
fn load_window_icon_from(path: &str) -> Option<winit::window::Icon> {
    let rgba = image::open(path).ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    winit::window::Icon::from_rgba(rgba.into_raw(), width, height).ok()
}

/// Icône fournie avec le paquet (`packaging/minecraft-rust.png`).
fn load_window_icon() -> Option<winit::window::Icon> {
    load_window_icon_from("packaging/minecraft-rust.png")
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let icon = load_window_icon();
            let mut attributes = WindowAttributes::default()
                .with_title("Rustasium")
                .with_inner_size(winit::dpi::LogicalSize::new(1280, 720));
            if let Some(icon) = icon.clone() {
                attributes = attributes.with_window_icon(Some(icon));
            }
            let window = Arc::new(
                event_loop
                    .create_window(attributes)
                    .expect("Impossible de créer la fenêtre"),
            );
            // Certaines plateformes ne reprennent pas l'icône des attributs de
            // création : on l'applique aussi explicitement (best-effort).
            if let Some(icon) = icon {
                window.set_window_icon(Some(icon));
            }

            // Initialiser le renderer
            let mut renderer = pollster::block_on(Renderer::new(window.clone()));

            // Créer le monde (avec générateur procédural)
            let mut world = World::new();
            world.render_distance = self.render_distance;

            // Générer les chunks initiaux autour du spawn (0, 0) - 5x5 pour le panorama
            for cx in -2..=2 {
                for cz in -2..=2 {
                    world.get_or_create_chunk(cx, cz);
                }
            }

            // Générer les meshes initiaux pour tous les chunks. Chaque mesh
            // stocké reçoit une révision (base du sync incrémental des buffers).
            // Bordures copiées AVANT le verrou du chunk principal (un seul
            // verrou de chunk tenu à la fois, cf. neighbor_borders).
            {
                let mut meshes_generated = 0;
                let keys: Vec<_> = world.chunks.keys().copied().collect();
                for key in keys {
                    let nb = world.neighbor_borders(key);
                    let Some(chunk_arc) = world.chunks.get(&key).cloned() else {
                        continue;
                    };
                    let mut sections = Vec::new();
                    if let Ok(mut chunk) = chunk_arc.lock() {
                        if chunk.dirty {
                            sections.extend(
                                crate::world::mesher::GreedyMesher::mesh_column_sections(
                                    &chunk, &nb,
                                )
                                .into_iter()
                                .map(|(sy, mesh)| {
                                    (
                                        crate::world::world::SectionKey::at(
                                            key.0,
                                            key.1,
                                            sy as usize,
                                        ),
                                        mesh,
                                    )
                                }),
                            );
                            chunk.dirty = false;
                        }
                    }
                    for (sk, mesh) in sections {
                        match mesh {
                            Some(mesh) => {
                                world.store_section_mesh(sk, mesh);
                                meshes_generated += 1;
                            }
                            None => {
                                world.meshed_sections.insert(sk);
                            }
                        }
                    }
                }
                let _ = meshes_generated;
            }

            // Diagnostic (activé par MC_STATS=1) : compte les blocs générés
            if std::env::var("MC_STATS").is_ok() {
                use crate::world::chunk::*;
                let (mut logs, mut leaves, mut plants, mut stairs, mut slabs) =
                    (0u64, 0u64, 0u64, 0u64, 0u64);
                let (mut coal, mut iron, mut gold, mut redstone, mut diamond) =
                    (0u64, 0u64, 0u64, 0u64, 0u64);
                for (_, chunk_arc) in &world.chunks {
                    if let Ok(chunk) = chunk_arc.lock() {
                        for i in 0..Chunk::block_count() {
                            match chunk.block_at_index(i) {
                                BLOCK_OAK_LOG => logs += 1,
                                BLOCK_OAK_LEAVES => leaves += 1,
                                BLOCK_GRASS_PLANT | BLOCK_POPPY | BLOCK_DANDELION => plants += 1,
                                BLOCK_OAK_STAIRS => stairs += 1,
                                BLOCK_OAK_SLAB => slabs += 1,
                                BLOCK_COAL_ORE => coal += 1,
                                BLOCK_IRON_ORE => iron += 1,
                                BLOCK_GOLD_ORE => gold += 1,
                                BLOCK_REDSTONE_ORE => redstone += 1,
                                BLOCK_DIAMOND_ORE => diamond += 1,
                                _ => {}
                            }
                        }
                    }
                }
                eprintln!(
                    "[STATS] oak_log={} leaves={} plants={} stairs={} slabs={}",
                    logs, leaves, plants, stairs, slabs
                );
                eprintln!(
                    "[STATS] coal={} iron={} gold={} redstone={} diamond={}",
                    coal, iron, gold, redstone, diamond
                );

                // Air souterrain (y 6..40) = volumes de cavernes
                let mut cave_air = 0u64;
                for (_, chunk_arc) in &world.chunks {
                    if let Ok(chunk) = chunk_arc.lock() {
                        for ci in 0..Chunk::block_count() {
                            if chunk.block_at_index(ci) == BLOCK_AIR {
                                let y = ci / (CHUNK_SIZE_X * CHUNK_SIZE_Z);
                                if y >= 6 && y < 40 {
                                    cave_air += 1;
                                }
                            }
                        }
                    }
                }
                eprintln!("[STATS] cavernes (air sous-terrain)={}", cave_air);
            }

            // Position de spawn Vanilla (`Climate.SpawnFinder`, graine par défaut
            // du monde = `World::new()` = 42) : sur la terre ferme, jamais dans une
            // rivière/océan où le joueur coulerait.
            let (sx, sz) = crate::world::gen::find_spawn(42);
            let spawn_pos = Point3::new(
                sx as f32 + 0.5,
                world.get_height(sx as f32, sz as f32) as f32 + 1.0,
                sz as f32 + 0.5,
            );
            let player = PlayerPhysics::new(spawn_pos);

            // Mobs (P5a) : outil de test `MC_AUTOPLAY` (3 mobs devant le spawn,
            // vache/cochon/zombie) — sans effet hors de ce mode.
            self.spawn_autoplay_mobs(&world, spawn_pos);

            // Les meshes de sections seront uploadés par la boucle de frame,
            // sous budget (`sync_chunk_meshes`).

            // Async mesher + décorateur hors frame
            let world_arc = Arc::new(Mutex::new(world));
            let mesher = AsyncMesher::new(world_arc.clone());
            let decorator = crate::world::world::AsyncDecorator::new(world_arc.clone());
            if let Ok(mut w) = world_arc.lock() {
                w.set_async_decoration(true);
            }

            self.window = Some(window);
            self.renderer = Some(renderer);
            self.world = world_arc;
            self.mesher = Some(mesher);
            self.decorator = Some(decorator);
            self.player = Some(player);

            // Configurer la matrice MVP initiale
            self.setup_mvp();
            self.last_fps_time = Instant::now();
            self.last_rebuild_time = Instant::now();

            // Capture souris
            self.release_mouse();
            self.mouse_grabbed = false;
            self.game_state = GameState::MainMenu;
            if !self.onboarding_done {
                self.game_state = GameState::Onboarding;
            }

            // Mode test : démarrer directement en jeu (capture d'écran sans interaction)
            if std::env::var("MC_AUTOPLAY").is_ok() {
                self.game_state = GameState::Playing;
            }
            // Ouverture directe `MC_OPEN_SAVE`/`MC_OPEN_WORLD` : maintenant que
            // le renderer a construit l'atlas et le registre de blocs, le
            // worker peut mailler les chunks initiaux avec les bons UV.
            self.open_startup_world_from_env();
            // Première frame : `on_redraw` gère ensuite le rythme (Poll ou
            // `WaitUntil(next_redraw_at)` selon `MaxFramerate`).
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    /// Réarme la vue à trois boutons en entrant dans les crédits et efface
    /// l'état de la vue défilement en sortant (voir `click_misc::credits`).
    ///
    /// Rythme de rendu : quand `on_redraw` a fixé une échéance
    /// (`MaxFramerate` < 260), l'event loop dort jusqu'à cette échéance au lieu
    /// de tourner en `Poll` (équivalent `GLFW.glfwWaitEventsTimeout` de
    /// `RenderSystem.limitDisplayFPS`).
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update_credits_view_lifecycle();
        if let Some(deadline) = self.next_redraw_at {
            if Instant::now() >= deadline {
                self.next_redraw_at = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Poll);
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Poll);
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.mouse_grabbed
                && self.game_state == GameState::Playing
                && self.worlds.loading.is_none()
            {
                if let Some(player) = &mut self.player {
                    player.camera.apply_mouse_delta(delta.0, delta.1);
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        // Gestion des entrées
        match &event {
            WindowEvent::KeyboardInput { event, .. } => {
                handle_keyboard_input(
                    &mut self.input_state,
                    event.physical_key,
                    event.state == ElementState::Pressed,
                );
            }
            WindowEvent::MouseInput { button, state, .. } => {
                handle_mouse_input(
                    &mut self.input_state,
                    *button,
                    *state == ElementState::Pressed,
                );
                // Fin du glissement de l'arbre des advancements.
                if *button == MouseButton::Left && *state == ElementState::Released {
                    advancements::end_drag();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                handle_mouse_motion(&mut self.input_state, position.x, position.y);
                if self.worlds.loading.is_some() {
                    return;
                }
                // Glissement de l'arbre des advancements
                // (`AdvancementsScreen.mouseDragged` → `AdvancementTab.scroll`).
                if self.game_state == GameState::Advancements
                    && self.input_state.is_mouse_pressed(MouseButton::Left)
                {
                    let (sw, sh) = self
                        .renderer
                        .as_ref()
                        .map(|r| r.screen_size())
                        .unwrap_or((1280, 720));
                    let scale = menu::gui_scale(sw, sh);
                    let (dx, dy) = self.input_state.consume_mouse_delta();
                    advancements::drag_by(dx / scale as f64, dy / scale as f64);
                }
                // Glisser dans une fenêtre de conteneur (`QUICK_CRAFT` continue).
                if matches!(
                    self.game_state,
                    GameState::Inventory | GameState::Crafting | GameState::Furnace
                ) {
                    self.on_container_drag(position.x as f32, position.y as f32);
                }
                // Glissement d'un slider (Vanilla : `mouseDragged` met à jour la valeur)
                if let Some((opt, rect)) = self.dragging_slider {
                    if self.input_state.is_mouse_pressed(MouseButton::Left) {
                        let (sw, sh) = self
                            .renderer
                            .as_ref()
                            .map(|r| r.screen_size())
                            .unwrap_or((1280, 720));
                        let scale = menu::gui_scale(sw, sh);
                        let mx = self.input_state.mouse_position.0 as f32;
                        let handle = 8.0 * scale;
                        let t =
                            ((mx - rect[0]) / (rect[2] - handle).max(1.0)).clamp(0.0, 1.0) as f64;
                        options::set_slider(opt, &mut self.opts, t);
                        if opt == options::Opt::Fov {
                            let fov = self.opts.get(options::Opt::Fov) as f32;
                            if let Some(p) = &mut self.player {
                                p.camera.settings.fov_base = fov;
                            }
                        }
                    } else {
                        self.dragging_slider = None;
                    }
                }
            }
            // Fichier déposé sur la fenêtre : `Screen.filesDragged` → écran
            // `PackSelectionScreen` (confirmation `pack.dropConfirm`).
            WindowEvent::DroppedFile(path) => {
                if self.game_state == GameState::DataPacks {
                    menu::queue_drop(path.clone());
                }
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                _ if self.worlds.loading.is_some() => {}
                winit::event::MouseScrollDelta::LineDelta(_, y) => {
                    if !self.spectator_wheel(*y) {
                        handle_scroll(&mut self.input_state, *y)
                    }
                }
                winit::event::MouseScrollDelta::PixelDelta(pos) => {
                    let y = pos.y as f32 * 0.1;
                    if !self.spectator_wheel(y) {
                        handle_scroll(&mut self.input_state, y)
                    }
                }
            },
            _ => {}
        }

        // Handle menu-specific keyboard input
        match &event {
            WindowEvent::KeyboardInput { event, .. } => {
                // WinScreen (crédits défilants) : Échap ferme la vue et revient
                // à `credits_prev` (aucun bouton dans WinScreen).
                if event.state == ElementState::Pressed
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape))
                    && self.game_state == GameState::Credits
                    && self.worlds.credits_scroll_view
                {
                    self.close_credits_screen();
                    return;
                }
                // Vanilla : Échap ferme l'écran comme un bouton (`ui.button.click`),
                // sauf en jeu / sur le titre / pendant une réassignation de touche.
                if event.state == ElementState::Pressed
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape))
                    && self.menu_escape_plays_click()
                {
                    self.play_ui_click();
                }
                if self.on_keyboard(
                    event_loop,
                    event.physical_key,
                    event.state == ElementState::Pressed,
                    event.text.as_deref(),
                ) {
                    return;
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if self.worlds.loading.is_some() {
                    return;
                }
                // `GameModeSwitcherScreen` (F3+F4) capte la souris : survol
                // (`GameModeSlot.isHoveredOrFocused`) et clic gauche (son
                // `ui.button.click`, sélection de l'icône). Aucun clic ne part
                // vers le jeu.
                if self.gm_switcher_open {
                    if *state == ElementState::Pressed && *button == MouseButton::Left {
                        let (sw, sh) = self
                            .renderer
                            .as_ref()
                            .map(|r| r.screen_size())
                            .unwrap_or((1280, 720));
                        let scale = menu::gui_scale(sw, sh);
                        let (mx, my) = self.input_state.mouse_position;
                        let (mx, my) = (mx as f32, my as f32);
                        if let Some(i) = super::gui::gamemode_slot_at(
                            sw as f32 / scale,
                            sh as f32 / scale,
                            scale,
                            mx,
                            my,
                        ) {
                            self.gm_hovered = i;
                            super::gui::reset_gamemode_first_mouse();
                            self.play_ui_click();
                        }
                    }
                    return;
                }
                if *state == ElementState::Pressed {
                    let (mx, my) = self.input_state.mouse_position;
                    let (mx, my) = (mx as f32, my as f32);
                    // Menu spectateur : seul le clic molette est traité
                    // (`MouseHandler` l.111, joueur spectateur). Les clics
                    // gauche/droit restent ceux du jeu.
                    if *button == MouseButton::Middle && self.spectator_mouse_press(*button) {
                        return;
                    }
                    // Son de clic Vanilla (`ui.button.click`) avant l'action, sur
                    // tout widget interactif (bouton, slider, cycle, case, onglet,
                    // slot de conteneur). Aucun son sur un clic vide.
                    if *button == MouseButton::Left
                        || *button == MouseButton::Right
                        || *button == MouseButton::Middle
                    {
                        let (sw, sh) = self
                            .renderer
                            .as_ref()
                            .map(|r| r.screen_size())
                            .unwrap_or((1280, 720));
                        let scale = menu::gui_scale(sw, sh);
                        self.emit_ui_click_at(mx, my, scale, sw as f32 / scale, sh as f32 / scale);
                    }
                    // Clics dans les menus (toutes les fenêtres hors-jeu)
                    match self.game_state {
                        // Chat ouvert : clic sur un lien web (`ChatScreen.mouseClicked`
                        // → `Screen.handleComponentClicked`), avant tout clic en jeu.
                        GameState::Playing if self.chat_open => {
                            if *button == MouseButton::Left {
                                self.on_chat_click(mx, my);
                            }
                        }
                        // Écran de mort (overlay en jeu) : Respawn / Title Screen
                        // (boutons inactifs les 20 premiers ticks, cf. death.rs).
                        GameState::Playing if self.dead => {
                            if *button == MouseButton::Left {
                                self.on_death_click(mx, my);
                            }
                        }
                        // Confirmation « Quit to title? » du DeathScreen.
                        GameState::Confirm if self.death_confirm_open() => {
                            if *button == MouseButton::Left {
                                self.on_death_confirm_click(mx, my);
                            }
                        }
                        // « Open to LAN » : intercepté ici pour gérer le champ de
                        // port (focus/défocus) — la branche de `click_misc.rs` ne
                        // reçoit plus ces clics.
                        GameState::ShareToLan => {
                            if *button == MouseButton::Left {
                                self.on_click_sharetolan(mx, my);
                            }
                        }
                        GameState::MainMenu
                        | GameState::Paused
                        | GameState::Settings
                        | GameState::OptionsSub
                        | GameState::SelectWorld
                        | GameState::Multiplayer
                        | GameState::CreateWorld
                        | GameState::EditServer
                        | GameState::DirectJoinServer
                        | GameState::GameRules
                        | GameState::DataPacks
                        | GameState::Confirm
                        | GameState::KeyBinds
                        | GameState::Language
                        | GameState::Credits
                        | GameState::Statistics
                        | GameState::Onboarding
                        | GameState::Advancements
                        | GameState::SocialInteractions
                        | GameState::Popup
                        | GameState::Telemetry
                        | GameState::Experiments => {
                            if *button == MouseButton::Left || *button == MouseButton::Right {
                                self.on_menu_click(event_loop, mx, my);
                            }
                        }
                        GameState::Inventory | GameState::Crafting | GameState::Furnace => {
                            match *button {
                                MouseButton::Left | MouseButton::Right => {
                                    self.on_container_click(mx, my, *button == MouseButton::Right);
                                }
                                // Clic molette = `ClickType.CLONE` (créatif).
                                MouseButton::Middle => self.on_container_middle_click(mx, my),
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                    // Clic gauche dans la fenêtre 252×140 (hors onglets) :
                    // démarre le glissement de l'arbre
                    // (`AdvancementsScreen.mouseClicked` → `isScrolling`).
                    if *button == MouseButton::Left && self.game_state == GameState::Advancements {
                        let (sw, sh) = self
                            .renderer
                            .as_ref()
                            .map(|r| r.screen_size())
                            .unwrap_or((1280, 720));
                        let scale = menu::gui_scale(sw, sh);
                        let l = advancements::advancements_layout(
                            sw as f32 / scale,
                            sh as f32 / scale,
                            scale,
                            &advancements::default_tabs(),
                        );
                        if menu::hit(l.window, mx, my) {
                            let roots = advancements::tab_roots();
                            if let Some(root) = roots.get(self.adv_tab) {
                                advancements::begin_drag(root);
                            }
                        }
                    }
                } else if matches!(
                    self.game_state,
                    GameState::Inventory | GameState::Crafting | GameState::Furnace
                ) {
                    // Relâchement : termine un glisser `QUICK_CRAFT` ou joue le
                    // clic différé (curseur non vide).
                    let (mx, my) = self.input_state.mouse_position;
                    self.on_container_release(mx as f32, my as f32, *button == MouseButton::Right);
                }
            }
            _ => {}
        }

        // Fermeture de la fenêtre (croix) : sauvegarde comme Pause → Quit,
        // sinon les modifications depuis la dernière sauvegarde sont perdues.
        if matches!(event, WindowEvent::CloseRequested) {
            self.save_world();
            event_loop.exit();
            return;
        }

        match event {
            WindowEvent::RedrawRequested => self.on_redraw(),
            WindowEvent::Resized(new_size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(new_size);
                    self.setup_mvp();
                }
            }
            WindowEvent::Focused(focused) => {
                if focused && !self.mouse_grabbed && self.game_state == GameState::Playing {
                    self.grab_mouse();
                } else if !focused {
                    self.release_mouse();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framerate_limit_interval_vanilla() {
        // 260 = Unlimited (`Options.UNLIMITED_FRAMERATE_CUTOFF`) : aucune
        // attente ; les valeurs < 260 imposent 1/limite seconde.
        assert!(framerate_interval(260).is_none());
        assert!(framerate_interval(300).is_none());
        assert_eq!(
            framerate_interval(60),
            Some(std::time::Duration::from_secs_f64(1.0 / 60.0))
        );
        let ms = framerate_interval(120).unwrap().as_secs_f64() * 1000.0;
        assert!((ms - 8.333).abs() < 0.01);
        assert_eq!(
            framerate_interval(10),
            Some(std::time::Duration::from_millis(100))
        );
    }

    #[test]
    fn missing_window_icon_is_skipped_without_panic() {
        assert!(load_window_icon_from("packaging/__icone_absente_pour_test__.png").is_none());
        assert!(load_window_icon_from("/chemin/inexistant/icon.png").is_none());
    }

    #[test]
    fn packaging_icon_loads_as_rgba_when_present() {
        if std::path::Path::new("packaging/minecraft-rust.png").is_file() {
            assert!(
                load_window_icon().is_some(),
                "l'icône RGBA du paquet doit se charger"
            );
        }
    }
}
