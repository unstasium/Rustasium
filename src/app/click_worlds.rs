// app/click_worlds.rs - clics des ecrans SelectWorld / CreateWorld / GameRules / DataPacks.
//
// Portage des interactions 1.20.1 :
//   · `SelectWorldScreen` : sélection, double-clic / clic sur la vignette =
//     jouer (`WorldListEntry.mouseClicked`, délai 250 ms), Edit → EditWorld,
//     Delete (ConfirmScreen), Re-Create (`recreateWorldData` → CreateWorld
//     pré-rempli), Cancel ;
//   · `EditWorldScreen` : champ nom, Reset Icon (supprime `icon.png` puis
//     grise), Open Folder, Make Backup, Open Backups Folder, Save (renommage),
//     Cancel ; Optimize reste grisé (pas de DataFixerUpper) ;
//   · `CreateWorldScreen` : onglets, cycle du type de monde
//     (`WorldCreationUiState.getNormalPresetList`), bouton Customize →
//     `CreateFlatWorldScreen` / `PresetFlatWorldScreen` (superflat) ou
//     `CreateBuffetWorldScreen` (biome unique), Game Rules (copie annulable),
//     Data Packs, Experiments, création (réglages persistés dans `level.json`).
use crate::ui::screens::create_world;
use crate::ui::screens::edit_world::EditWorldState;
use crate::*;

impl App {
    /// Clics des ecrans de mondes (selection, creation, regles, packs).
    pub fn on_click_worlds(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        // `GenericDirtMessageScreen.shouldCloseOnEsc() = false` : tant que le
        // monde se charge, aucun clic n'est traité.
        if self.worlds.loading.is_some() {
            return;
        }
        match self.game_state {
            GameState::SelectWorld => {
                if self.worlds.edit_world.is_some() {
                    self.on_click_edit_world(mx, my, scale, gw, gh);
                    return;
                }
                let l = menu::select_world_layout(gw, gh, scale);
                if menu::hit(l.cancel, mx, my) {
                    self.game_state = GameState::MainMenu;
                    return;
                }
                if menu::hit(l.search, mx, my) {
                    self.world_search_focused = true;
                }
                if menu::hit(l.create, mx, my) {
                    self.reset_create_world();
                    self.game_state = GameState::CreateWorld;
                    return;
                }
                // Sélection dans la liste : clic sur la vignette (x − rowLeft ≤ 32)
                // ou double-clic (< 250 ms) lance le monde (`WorldListEntry.mouseClicked`).
                for i in 0..self.world_entries.len() {
                    let r = menu::select_world_entry_rect(gw, scale, i, self.worlds.scroll);
                    if !menu::hit(r, mx, my) {
                        continue;
                    }
                    let orig = self.world_entries[i].0;
                    self.world_selected = Some(orig);
                    let on_icon = mx - r[0] <= 32.0 * scale;
                    let double = matches!(
                        self.worlds.last_click,
                        Some((o, t)) if o == orig && t.elapsed().as_millis() < 250
                    );
                    if on_icon || double {
                        self.worlds.last_click = None;
                        self.play_world(orig);
                    } else {
                        self.worlds.last_click = Some((orig, Instant::now()));
                    }
                    return;
                }
                let Some(orig) = self.world_selected else {
                    return;
                };
                if menu::hit(l.select, mx, my) {
                    self.play_world(orig);
                } else if menu::hit(l.edit, mx, my) {
                    self.open_edit_world(orig);
                } else if menu::hit(l.delete, mx, my) {
                    let Some(save) = self.world_saves.get(orig) else {
                        return;
                    };
                    // Monde Java : lecture seule — aucune confirmation ni
                    // suppression (`saves::delete` refuse aussi, défense en
                    // profondeur).
                    if save.is_java() {
                        eprintln!("[WORLD] monde Java en lecture seule : suppression refusée");
                        return;
                    }
                    let name = save.name.clone();
                    self.confirm_title =
                        crate::minecraft_data::lang("selectWorld.deleteQuestion").to_string();
                    self.confirm_lines =
                        vec![crate::minecraft_data::lang("selectWorld.deleteWarning")
                            .replace("%s", &name)];
                    self.confirm_yes =
                        crate::minecraft_data::lang("selectWorld.deleteButton").to_string();
                    self.confirm_no = crate::minecraft_data::lang("gui.cancel").to_string();
                    self.confirm_action = ConfirmAction::DeleteWorld(orig);
                    self.confirm_link_url = None;
                    self.confirm_link_trusted = false;
                    self.confirm_prev = Some(GameState::SelectWorld);
                    self.game_state = GameState::Confirm;
                } else if menu::hit(l.recreate, mx, my) {
                    self.recreate_world(orig);
                }
            }
            GameState::CreateWorld => {
                // Écrans de personnalisation modaux (superflat / biome unique).
                if self.worlds.create_flat_presets.is_some() {
                    self.on_click_flat_presets(mx, my, scale, gw, gh);
                    return;
                }
                if self.worlds.create_flat_editor.is_some() {
                    self.on_click_flat_editor(mx, my, scale, gw, gh);
                    return;
                }
                if self.worlds.create_biome_editor.is_some() {
                    self.on_click_biome_editor(mx, my, scale, gw, gh);
                    return;
                }
                let l = menu::create_world_layout(gw, gh, scale);
                // Barre d'onglets
                for (k, r) in l.tabs.iter().enumerate() {
                    if menu::hit(*r, mx, my) {
                        self.create_tab = k;
                        return;
                    }
                }
                // Pied de page
                if menu::hit(l.cancel, mx, my) {
                    self.game_state = GameState::SelectWorld;
                    return;
                }
                if menu::hit(l.create, mx, my) {
                    self.create_world_from_form();
                    return;
                }
                // Contenu de l'onglet actif
                let hardcore = create_world::is_hardcore(self.create_gamemode);
                match self.create_tab {
                    0 => {
                        if menu::hit(l.name, mx, my) {
                            self.create_focus = 1;
                        } else if menu::hit(l.game_mode, mx, my) {
                            // `SelectedGameMode` : SURVIVAL → HARDCORE → CREATIVE.
                            let previous = self.create_gamemode;
                            self.create_gamemode = (previous + 1) % 3;
                            // `WorldCreationUiState.isAllowCheats` quand
                            // `allowCheats == null` : défaut Créatif = ON. Si la
                            // valeur affichée était encore le défaut du mode
                            // précédent, elle suit le nouveau mode.
                            let previous_default = previous == 2;
                            let next_default = self.create_gamemode == 2;
                            if self.create_allow_cheats == previous_default {
                                self.create_allow_cheats = next_default;
                            }
                            self.create_focus = 0;
                        } else if menu::hit(l.difficulty, mx, my) && !hardcore {
                            // `Difficulty.values()` : PEACEFUL, EASY, NORMAL, HARD.
                            self.create_difficulty = (self.create_difficulty + 1) % 4;
                            self.create_focus = 0;
                        } else if menu::hit(l.allow_cheats, mx, my) && !hardcore {
                            self.create_allow_cheats = !self.create_allow_cheats;
                            self.create_focus = 0;
                        }
                    }
                    1 => {
                        if menu::hit(l.seed, mx, my) {
                            self.create_focus = 2;
                        } else if menu::hit(l.world_type, mx, my) {
                            // Cycle `WorldCreationUiState.getNormalPresetList`.
                            self.worlds.create_world_type =
                                (self.worlds.create_world_type + 1) % saves::WORLD_TYPES.len();
                            // `WorldCreationUiState.setWorldType` :
                            // `updateDimensions(holder.createWorldDimensions())`
                            // → les personnalisations repartent des défauts du
                            // preset (flat getDefault / single biome plains).
                            self.worlds.create_flat_settings = None;
                            self.worlds.create_biome = None;
                            self.create_focus = 0;
                        } else if menu::hit(l.customize, mx, my) {
                            // `customizeTypeButton.onPress` → `openPresetEditor`
                            // (actif seulement si un PresetEditor existe).
                            if create_world::has_preset_editor(self.worlds.create_world_type) {
                                self.open_preset_editor();
                            }
                            self.create_focus = 0;
                        } else if menu::hit(l.structures, mx, my) {
                            self.create_structures = !self.create_structures;
                            self.create_focus = 0;
                        } else if menu::hit(l.bonus, mx, my) && !hardcore {
                            self.create_bonus = !self.create_bonus;
                            self.create_focus = 0;
                        }
                    }
                    _ => {
                        // Onglet More : Game Rules / Data Packs / Experiments.
                        if menu::hit(l.game_rules, mx, my) {
                            // `EditGameRulesScreen` édite une **copie** : snapshot
                            // pris ici, restauré si l'écran est annulé.
                            self.worlds.rules_snapshot = Some(self.game_rules.snapshot());
                            self.rules_scroll = 0.0;
                            self.rules_focus = None;
                            self.game_state = GameState::GameRules;
                        } else if menu::hit(l.data_packs, mx, my) {
                            // `PackSelectionScreen` avec le repository de data
                            // packs : Default obligatoire, Bundles optionnel et
                            // packs déposés (dossier temporaire de création).
                            menu::open_data_packs(&self.worlds.data_packs);
                            self.packs_return = GameState::CreateWorld;
                            self.game_state = GameState::DataPacks;
                        } else if menu::hit(l.experiments, mx, my) {
                            // Expériences : packs expérimentaux (bundle) — les
                            // choix précédents sont conservés à la réouverture.
                            let tr = |k: &str, d: &str| crate::ui::lang_or(k, d);
                            let previous: Vec<(String, bool)> = self
                                .experiments_packs
                                .iter()
                                .map(|p| (p.id.clone(), p.enabled))
                                .collect();
                            let enabled = |id: &str| previous.iter().any(|(i, e)| i == id && *e);
                            self.experiments_packs = vec![experiments::ExperimentPack {
                                id: "bundle".to_string(),
                                title: tr("dataPack.bundle.name", "Bundle"),
                                description: tr(
                                    "dataPack.bundle.description",
                                    "Enables experimental Bundle item (feature)",
                                ),
                                enabled: enabled("bundle"),
                            }];
                            self.experiments_prev = GameState::CreateWorld;
                            self.game_state = GameState::Experiments;
                        }
                    }
                }
            }
            GameState::GameRules => {
                let l = menu::game_rules_layout(gw, gh, scale);
                if menu::hit(l.done, mx, my) {
                    // « Done » : la copie éditée remplace les règles du monde.
                    self.rules_focus = None;
                    self.worlds.rules_snapshot = None;
                    self.game_state = GameState::CreateWorld;
                    return;
                }
                if menu::hit(l.cancel, mx, my) {
                    // « Cancel » : restauration de l'état d'entrée (`snapshot`).
                    self.rules_focus = None;
                    if let Some(snapshot) = self.worlds.rules_snapshot.take() {
                        self.game_rules = snapshot;
                    }
                    self.game_state = GameState::CreateWorld;
                    return;
                }
                let rows = menu::game_rules_rows(&self.game_rules);
                for (i, row) in rows.iter().enumerate() {
                    let (_, top, widget) = menu::game_rules_row_pos(gw, i, self.rules_scroll);
                    let top_px = top * scale;
                    if top_px + 24.0 * scale < l.list[1] || top_px > l.list[1] + l.list[3] {
                        continue;
                    }
                    let r = [
                        widget[0] * scale,
                        widget[1] * scale,
                        widget[2] * scale,
                        widget[3] * scale,
                    ];
                    match row {
                        menu::RuleRow::BoolRule { id, .. } => {
                            if menu::hit(r, mx, my) {
                                self.game_rules.toggle(id);
                                return;
                            }
                        }
                        menu::RuleRow::IntRule { id, value, .. } => {
                            if menu::hit(r, mx, my) {
                                self.rules_focus = Some(id.to_string());
                                self.rules_edit = value.to_string();
                                return;
                            }
                        }
                        menu::RuleRow::Category(_) => {}
                    }
                }
            }
            GameState::DataPacks => {
                let action = menu::click_pack_selection(mx, my, scale, gw, gh);
                // Erreur de copie d'un pack déposé : PopupScreen Vanilla.
                if let Some(error) = menu::take_pack_error() {
                    let title = crate::ui::lang_or("pack.copyFailure", "Failed to copy packs");
                    self.open_message(&title, &error);
                    return;
                }
                match action {
                    menu::PackClick::Done => {
                        // `PackScreen.close()` : l'ordre affiché est inversé pour
                        // produire `DataPackConfig.Enabled` (basse → haute priorité).
                        if self.packs_return == GameState::CreateWorld {
                            if let Some(ids) = menu::selected_data_pack_ids() {
                                self.worlds.data_packs = ids;
                            }
                        }
                        menu::close_pack_selection();
                        self.game_state = self.packs_return;
                    }
                    menu::PackClick::OpenFolder => {
                        if let Some(folder) = menu::folder_for_active_screen() {
                            crate::app::settings::open_url(&folder.display().to_string());
                        }
                    }
                    menu::PackClick::None | menu::PackClick::Changed => {}
                }
            }
            _ => {}
        }
    }

    // ─────────────────────────── Actions SelectWorld ────────────────────────

    /// Lance un monde sauvegardé (`WorldListEntry.joinWorld` → `loadWorld`) :
    /// date de dernière partie écrite (mondes natifs uniquement), puis
    /// chargement **non bloquant** — un monde Java reste jouable en lecture seule.
    pub fn play_world(&mut self, orig: usize) {
        if orig >= self.world_saves.len() {
            return;
        }
        let mut save = self.world_saves[orig].clone();
        // Monde Java : lecture seule — ne pas écrire `last_played` dans son
        // dossier (`saves::write` l'ignore déjà, on évite l'appel explicite).
        if !save.is_java() {
            save.last_played = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = saves::write(&save);
        }
        self.start_world(&save);
    }

    /// Ouvre `EditWorldScreen` (`WorldListEntry.editWorld`).
    ///
    /// Le champ nom réutilise `App::world_search` (la saisie clavier de
    /// SelectWorld écrit dedans, cf. `keyboard.rs` hors périmètre) ; le filtre
    /// de recherche est restauré à la fermeture.
    ///
    /// Monde Java : l'écran s'ouvre **en lecture seule** (Open Folder / Backup
    /// restent utiles, mais Save ne renomme rien, cf. `on_click_edit_world`).
    pub fn open_edit_world(&mut self, orig: usize) {
        let Some(save) = self.world_saves.get(orig) else {
            return;
        };
        self.worlds.edit_world = Some(EditWorldState {
            orig,
            prev_search: self.world_search.clone(),
            status: None,
            reset_icon_active: crate::ui::screens::edit_world::icon_present(save),
        });
        self.world_search = save.name.clone();
        self.world_search_focused = false;
    }

    /// Ferme EditWorld en restaurant le filtre de recherche.
    pub fn close_edit_world(&mut self) {
        if let Some(state) = self.worlds.edit_world.take() {
            self.world_search = state.prev_search;
        }
        self.world_search_focused = false;
    }

    /// Clics d'`EditWorldScreen` (écran modal au-dessus de SelectWorld).
    fn on_click_edit_world(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = crate::ui::screens::edit_world::edit_world_layout(gw, gh, scale);
        let Some(orig) = self.worlds.edit_world.as_ref().map(|e| e.orig) else {
            return;
        };
        if menu::hit(l.name, mx, my) {
            self.world_search_focused = true;
            return;
        }
        if menu::hit(l.reset_icon, mx, my) {
            // `EditWorldScreen` resetIcon : bouton actif seulement si `icon.png`
            // existe ; suppression silencieuse puis `button.active = false`.
            let active = self
                .worlds
                .edit_world
                .as_ref()
                .is_some_and(|s| s.reset_icon_active);
            if active {
                if let Some(save) = self.world_saves.get(orig).cloned() {
                    crate::ui::screens::edit_world::reset_icon(&save);
                }
                if let Some(state) = self.worlds.edit_world.as_mut() {
                    state.reset_icon_active = false;
                }
            }
            return;
        }
        if menu::hit(l.cancel, mx, my) {
            self.close_edit_world();
            return;
        }
        if menu::hit(l.save, mx, my) {
            // Monde Java : lecture seule (`saves::rename` refuse déjà) — aucun
            // renommage, l'écran reste ouvert sur le nom d'origine.
            if self.world_saves.get(orig).is_some_and(|s| s.is_java()) {
                eprintln!("[WORLD] monde Java en lecture seule : renommage refusé");
                return;
            }
            let name = self.world_search.trim().to_string();
            if name.is_empty() {
                return; // Save désactivé (responder du Java).
            }
            let Some(save) = self.world_saves.get(orig).cloned() else {
                return;
            };
            if let Some(renamed) = saves::rename(&save, &name) {
                self.world_saves = saves::list();
                self.world_selected = self.world_saves.iter().position(|s| s.dir == renamed.dir);
                self.close_edit_world();
            } else if let Some(state) = self.worlds.edit_world.as_mut() {
                // Échec (collision de dossier, disque) : l'ancien nom est gardé.
                // `SystemToast.onWorldAccessFailure` → `selectWorld.access_failure`.
                state.status = Some((
                    crate::ui::lang_or("selectWorld.access_failure", "Failed to access world"),
                    Instant::now(),
                ));
            }
            return;
        }
        if menu::hit(l.open_folder, mx, my) {
            if let Some(save) = self.world_saves.get(orig) {
                let path = saves::world_path(&save.dir);
                // Même mécanisme que les liens existants (`app/settings.rs`).
                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
            }
            return;
        }
        if menu::hit(l.backup, mx, my) {
            if let Some(save) = self.world_saves.get(orig).cloned() {
                let status = match saves::backup(&save) {
                    Some((path, size)) => {
                        let created =
                            crate::ui::lang_or("selectWorld.edit.backupCreated", "Backed up: %s")
                                .replace("%s", &save.dir);
                        let size_label =
                            crate::ui::lang_or("selectWorld.edit.backupSize", "size: %s MB")
                                .replace(
                                    "%s",
                                    &format!("{}", (size as f64 / 1_048_576.0).ceil() as u64),
                                );
                        eprintln!("[BACKUP] {} ({})", path.display(), size);
                        format!("{created} ({size_label})")
                    }
                    None => crate::ui::lang_or("selectWorld.edit.backupFailed", "Backup failed"),
                };
                if let Some(state) = self.worlds.edit_world.as_mut() {
                    state.status = Some((status, Instant::now()));
                }
            }
            return;
        }
        if menu::hit(l.backup_folder, mx, my) {
            // `FileUtil.createDirectoriesSafe(path)` puis `openFile` (Vanilla).
            let root = saves::backups_root();
            let _ = std::fs::create_dir_all(&root);
            let _ = std::process::Command::new("xdg-open").arg(root).spawn();
            return;
        }
        // Optimize World reste grisé (pas de DataFixerUpper, cf. ui/screens/edit_world.rs).
    }

    // ────────────────── Personnalisation CreateWorld (superflat / biome) ────

    /// `CreateWorldScreen.WorldTab.openPresetEditor` : ouvre l'éditeur du
    /// `PresetEditor` du type courant (`FLAT` → CreateFlatWorldScreen,
    /// `SINGLE_BIOME_SURFACE` → CreateBuffetWorldScreen).
    pub fn open_preset_editor(&mut self) {
        self.close_create_customize_screens();
        match self.worlds.create_world_type {
            saves::WORLD_TYPE_FLAT => {
                let generator = self
                    .worlds
                    .create_flat_settings
                    .clone()
                    .unwrap_or_else(crate::ui::screens::flat_world::default_flat_settings);
                self.worlds.create_flat_editor = Some(
                    crate::ui::screens::flat_world::FlatWorldState::new(generator),
                );
            }
            4 => {
                let biome = self.worlds.create_biome.clone();
                self.worlds.create_biome_editor =
                    Some(crate::ui::screens::single_biome::SingleBiomeState::new(
                        biome.as_deref(),
                    ));
            }
            _ => {}
        }
    }

    /// Ferme les éditeurs de personnalisation (retour à CreateWorld / reset).
    pub fn close_create_customize_screens(&mut self) {
        self.worlds.create_flat_presets = None;
        self.worlds.create_flat_editor = None;
        self.worlds.create_biome_editor = None;
    }

    /// Clics de `CreateFlatWorldScreen` (modal au-dessus de CreateWorld).
    fn on_click_flat_editor(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        use crate::ui::screens::flat_world::{self, flat_world_layout, PresetFlatWorldState};
        let l = flat_world_layout(gw, gh, scale);
        // Liste des couches (affichées de haut en bas).
        if let Some(state) = self.worlds.create_flat_editor.as_mut() {
            if let Some(row) = flat_world::list_row_at(
                mx,
                my,
                scale,
                gw,
                l.y0,
                l.y1,
                state.scroll,
                24.0,
                state.rows(),
                220.0,
                (gw as i32 - 70) as f32,
            ) {
                state.select_row(row);
                return;
            }
        }
        if menu::hit(l.remove, mx, my) {
            if let Some(state) = self.worlds.create_flat_editor.as_mut() {
                state.remove_selected();
                let max = state.max_scroll(gh);
                state.scroll = state.scroll.clamp(0.0, max);
            }
            return;
        }
        if menu::hit(l.presets, mx, my) {
            // `PresetFlatWorldScreen(parent)` : édite une copie des réglages du
            // parent ; « Use Preset » fera `parent.setConfig(...)`.
            if let Some(state) = self.worlds.create_flat_editor.as_ref() {
                self.worlds.create_flat_presets =
                    Some(PresetFlatWorldState::new(&state.generator));
            }
            return;
        }
        if menu::hit(l.done, mx, my) {
            // `applySettings.accept(generator)` → `uiState.updateDimensions`.
            if let Some(state) = self.worlds.create_flat_editor.take() {
                self.worlds.create_flat_settings = Some(state.generator);
            }
            return;
        }
        if menu::hit(l.cancel, mx, my) {
            // `setScreen(parent)` : aucune modification appliquée.
            self.worlds.create_flat_editor = None;
        }
    }

    /// Clics de `PresetFlatWorldScreen`.
    fn on_click_flat_presets(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        use crate::ui::screens::flat_world;
        let l = flat_world::flat_preset_layout(gw, gh, scale);
        if menu::hit(l.export, mx, my) {
            if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                state.focused = true;
            }
            return;
        }
        // Tout clic hors de l'EditBox retire son focus (`Screen.mouseClicked`).
        if let Some(state) = self.worlds.create_flat_presets.as_mut() {
            state.focused = false;
        }
        // Liste des presets.
        let clicked_row = self.worlds.create_flat_presets.as_ref().and_then(|state| {
            flat_world::list_row_at(
                mx,
                my,
                scale,
                gw,
                l.y0,
                l.y1,
                state.scroll,
                24.0,
                flat_world::flat_presets().len(),
                220.0,
                (gw as i32 / 2 + 124) as f32,
            )
        });
        if let Some(row) = clicked_row {
            if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                state.select_preset(row);
                state.focused = false;
            }
            return;
        }
        if menu::hit(l.select, mx, my) {
            // `PresetFlatWorldScreen` « Use Preset » : `fromString(export)`
            // puis `parent.setConfig(...)` et retour à `CreateFlatWorldScreen`.
            let active = self
                .worlds
                .create_flat_presets
                .as_ref()
                .is_some_and(|s| s.select_active());
            if active {
                if let Some(preset_state) = self.worlds.create_flat_presets.take() {
                    if let Some(parent) = self.worlds.create_flat_editor.as_mut() {
                        preset_state.apply_to(&mut parent.generator);
                        // `Minecraft.setScreen(parent)` → `parent.init()` :
                        // nouvelle DetailsList, sélection et scroll remis à zéro.
                        parent.selected_row = None;
                        parent.scroll = 0.0;
                    }
                }
            }
            return;
        }
        if menu::hit(l.cancel, mx, my) {
            // `setScreen(parent)` : réglages du parent inchangés, liste
            // reconstruite par `init()`.
            self.worlds.create_flat_presets = None;
            if let Some(parent) = self.worlds.create_flat_editor.as_mut() {
                parent.selected_row = None;
                parent.scroll = 0.0;
            }
        }
    }

    /// Clics de `CreateBuffetWorldScreen` (biome unique).
    fn on_click_biome_editor(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        use crate::ui::screens::single_biome;
        let l = single_biome::single_biome_layout(gw, gh, scale);
        let clicked_row = self.worlds.create_biome_editor.as_ref().and_then(|state| {
            single_biome::biome_row_at(mx, my, scale, gw, gh, state.scroll)
        });
        if let Some(row) = clicked_row {
            if let Some(state) = self.worlds.create_biome_editor.as_mut() {
                state.select_row(row);
            }
            return;
        }
        if menu::hit(l.done, mx, my) {
            // `applySettings.accept(biome)` → `fixedBiomeConfigurator`.
            let selected = self
                .worlds
                .create_biome_editor
                .as_ref()
                .and_then(|s| s.selected.map(|_| s.biome.clone()));
            if let Some(biome) = selected {
                self.worlds.create_biome = Some(biome);
                self.worlds.create_biome_editor = None;
            }
            return;
        }
        if menu::hit(l.cancel, mx, my) {
            self.worlds.create_biome_editor = None;
        }
    }

    /// Re-Create (`WorldListEntry.recreateWorld` → `CreateWorldScreen.createFromExisting`) :
    /// relit les réglages du monde et rouvre CreateWorld pré-rempli (même nom,
    /// même graine, mêmes options). Le dossier est dédoublé à la création
    /// (`find_available_dir` → « X (1) »), comme `FileUtil.findAvailableName`.
    ///
    /// Un monde Java donne un nouveau monde **natif** : seuls les champs
    /// `WorldSave` sont repris, le dossier Java d'origine n'est jamais touché.
    pub fn recreate_world(&mut self, orig: usize) {
        let Some(save) = self.world_saves.get(orig) else {
            return;
        };
        let c = saves::creation_from_save(save);
        self.create_name = c.name;
        self.create_seed = c.seed.to_string();
        // UI : 0 = Survie, 1 = Hardcore, 2 = Créatif (le Java ne distingue pas
        // Aventure ici : `gameType().isSurvival()` sinon).
        self.create_gamemode = if c.game_mode == 1 { 2 } else { 0 };
        self.create_difficulty = c.difficulty.min(3);
        self.create_allow_cheats = c.allow_cheats;
        self.create_structures = c.generate_structures;
        self.create_bonus = c.bonus_chest;
        self.worlds.create_world_type = c.world_type.min(saves::WORLD_TYPES.len() - 1);
        // `createFromExisting` reprend les dimensions du monde existant :
        // réglages superflat / biome fixe sauvegardés.
        self.worlds.create_flat_settings = c.flat_settings.clone();
        self.worlds.create_biome = c.single_biome.clone();
        self.close_create_customize_screens();
        self.game_rules = gamerules::GameRules::from_map(&c.game_rules);
        self.worlds.data_packs = if c.data_packs.is_empty() {
            vec!["vanilla".to_string()]
        } else {
            c.data_packs.clone()
        };
        self.experiments_packs = c
            .experiments
            .iter()
            .map(|id| experiments::ExperimentPack {
                id: id.clone(),
                title: crate::ui::lang_or(&format!("dataPack.{id}.name"), id),
                description: crate::ui::lang_or(&format!("dataPack.{id}.description"), ""),
                enabled: true,
            })
            .collect();
        self.create_tab = 0;
        self.create_focus = 1;
        self.game_state = GameState::CreateWorld;
    }

    /// Réinitialise le formulaire de création (`WorldCreationUiState` neuf,
    /// `CreateWorldScreen.openFresh`) : Survie, Normal, structures activées,
    /// pas de bonus chest, type Normal, nom « New World ».
    pub fn reset_create_world(&mut self) {
        self.create_name = crate::ui::lang_or("selectWorld.newWorld", "New World");
        self.create_seed.clear();
        // `WorldCreationUiState.gameMode = SURVIVAL`, `difficulty = NORMAL`,
        // `generateStructures = WorldOptions.DEFAULT.generateStructures()` (true),
        // `bonusChest = false`, `allowCheats = null` → false en Survie.
        self.create_gamemode = 0;
        self.create_focus = 1;
        self.create_tab = 0;
        self.create_difficulty = 2;
        self.create_allow_cheats = false;
        self.create_structures = true;
        self.create_bonus = false;
        self.worlds.create_world_type = 0;
        self.worlds.create_flat_settings = None;
        self.worlds.create_biome = None;
        self.close_create_customize_screens();
        self.worlds.data_packs = vec!["vanilla".to_string()];
        self.experiments_packs.clear();
        self.game_rules = gamerules::GameRules::default();
    }

    /// Bouton « Create New World » : assemble `WorldCreation` (seed parsée comme
    /// `WorldOptions.parseSeed`) puis crée le monde et le charge.
    pub fn create_world_from_form(&mut self) {
        let name = if self.create_name.trim().is_empty() {
            crate::ui::lang_or("selectWorld.newWorld", "New World")
        } else {
            self.create_name.trim().to_string()
        };
        // `CreateWorldScreen.createLevelSettings` : Hardcore = GameType.SURVIVAL,
        // difficulté HARD, cheats off, bonus chest off (`uiState` les force).
        let world_type = self
            .worlds
            .create_world_type
            .min(saves::WORLD_TYPES.len() - 1);
        let c = saves::WorldCreation {
            name,
            seed: saves::parse_seed(&self.create_seed),
            game_mode: if self.create_gamemode == 2 { 1 } else { 0 },
            difficulty: create_world::effective_difficulty(
                self.create_gamemode,
                self.create_difficulty,
            ),
            allow_cheats: create_world::effective_allow_cheats(
                self.create_gamemode,
                self.create_allow_cheats,
            ),
            generate_structures: self.create_structures,
            bonus_chest: create_world::effective_bonus_chest(
                self.create_gamemode,
                self.create_bonus,
            ),
            world_type,
            game_rules: self.game_rules.to_map(),
            data_packs: if self.worlds.data_packs.is_empty() {
                vec!["vanilla".to_string()]
            } else {
                self.worlds.data_packs.clone()
            },
            experiments: self
                .experiments_packs
                .iter()
                .filter(|p| p.enabled)
                .map(|p| p.id.clone())
                .collect(),
            flat_settings: if world_type == saves::WORLD_TYPE_FLAT {
                Some(
                    self.worlds
                        .create_flat_settings
                        .clone()
                        .unwrap_or_else(
                            crate::ui::screens::flat_world::default_flat_settings,
                        ),
                )
            } else {
                None
            },
            single_biome: if world_type == 4 {
                Some(
                    self.worlds
                        .create_biome
                        .clone()
                        .unwrap_or_else(|| "minecraft:plains".to_string()),
                )
            } else {
                None
            },
        };
        if let Some(save) = saves::create_from(&c) {
            // Les packs déposés dans l'écran Data Packs (dossier temporaire)
            // sont copiés dans `<monde>/datapacks/`, comme
            // `CreateWorldScreen.createNewWorld` (packs `vanilla`/`bundle`
            // internes ignorés).
            let world_dir = saves::world_path(&save.dir);
            for error in menu::copy_selected_data_packs_to(&world_dir, &save.data_packs) {
                eprintln!("[PACKS] copie data pack : {error}");
            }
            self.world_saves = saves::list();
            self.world_selected = self.world_saves.iter().position(|s| s.dir == save.dir);
            self.start_new_world(&save);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// Crée un `WorldSave` réel sous `./saves` et l'installe dans l'App.
    fn install_world(app: &mut App, tag: &str, mut save: saves::WorldSave) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = format!("__test_cw_{tag}_{}_{nanos}", std::process::id());
        save.dir = dir.clone();
        std::fs::create_dir_all(saves::world_path(&dir)).unwrap();
        saves::write(&save).unwrap();
        app.world_saves = vec![save];
        app.world_selected = Some(0);
        dir
    }

    fn cleanup(dir: &str) {
        let _ = std::fs::remove_dir_all(saves::world_path(dir));
    }

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    /// Nom unique (les tests tournent en parallèle sur le même `./saves`).
    fn unique(tag: &str) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("Test{tag}{}", nanos % 1_000_000_000)
    }

    /// Installe un monde dont le **dossier** est `slugify(name)` (pour tester
    /// les collisions de noms comme le fait le disque réel).
    fn install_world_named(app: &mut App, name: &str, seed: i64) -> String {
        let dir = saves::slugify(name);
        std::fs::create_dir_all(saves::world_path(&dir)).unwrap();
        let save = saves::WorldSave {
            name: name.to_string(),
            seed,
            dir: dir.clone(),
            ..saves::WorldSave::default()
        };
        saves::write(&save).unwrap();
        app.world_saves = vec![save];
        app.world_selected = Some(0);
        dir
    }

    /// EditWorld → Save : dossier renommé, `level.json` réécrit, filtre restauré.
    #[test]
    fn edit_world_save_renames_folder() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let old_name = unique("EditMe");
        let new_name = unique("Renamed");
        let dir = install_world_named(&mut app, &old_name, 7);
        app.game_state = GameState::SelectWorld;
        app.world_search = "filtre".to_string();

        app.open_edit_world(0);
        assert!(app.worlds.edit_world.is_some());
        assert_eq!(
            app.world_search, old_name,
            "le champ nom reprend le nom du monde"
        );

        app.world_search = new_name.clone();
        let l = crate::ui::screens::edit_world::edit_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.save);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);

        assert!(
            app.worlds.edit_world.is_none(),
            "l'écran se ferme après Save"
        );
        assert_eq!(
            app.world_search, "filtre",
            "le filtre de recherche est restauré"
        );
        assert!(!saves::world_path(&dir).exists(), "ancien dossier renommé");
        assert!(saves::world_path(&new_name).join("level.json").exists());
        // Le monde renommé est sélectionné (dossier retrouvé après `list()`).
        let selected = &app.world_saves[app.world_selected.expect("sélection conservée")];
        assert_eq!(selected.name, new_name);
        assert_eq!(selected.dir, new_name);
        cleanup(&new_name);
    }

    /// EditWorld → Cancel : aucun renommage, filtre restauré.
    #[test]
    fn edit_world_cancel_keeps_name() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "cancel",
            saves::WorldSave {
                name: "KeepMe".into(),
                seed: 7,
                ..saves::WorldSave::default()
            },
        );
        app.game_state = GameState::SelectWorld;
        app.open_edit_world(0);
        app.world_search = "Changed".to_string();
        let l = crate::ui::screens::edit_world::edit_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.cancel);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(app.worlds.edit_world.is_none());
        assert!(
            saves::world_path(&dir).exists(),
            "le monde n'est pas renommé"
        );
        assert_eq!(app.world_saves[0].name, "KeepMe");
        cleanup(&dir);
    }

    /// Re-Create : le formulaire CreateWorld est pré-rempli avec les réglages
    /// du monde (nom, graine, difficulté, cheats, structures, type, game rules).
    #[test]
    fn recreate_prefills_create_form() {
        let mut app = test_app();
        let save = saves::WorldSave {
            name: "Original".into(),
            seed: -12345,
            game_mode: 1,
            difficulty: 3,
            allow_cheats: true,
            generate_structures: false,
            bonus_chest: true,
            world_type: saves::WORLD_TYPE_FLAT,
            game_rules: std::collections::HashMap::from([("keepInventory".to_string(), 1)]),
            experiments: vec!["bundle".to_string()],
            ..saves::WorldSave::default()
        };
        let dir = install_world(&mut app, "recreate", save);
        app.game_state = GameState::SelectWorld;
        app.recreate_world(0);

        assert_eq!(app.game_state, GameState::CreateWorld);
        assert_eq!(app.create_name, "Original");
        assert_eq!(app.create_seed, "-12345", "graine pré-remplie (numérique)");
        assert_eq!(app.create_gamemode, 2, "créatif → index UI 2");
        assert_eq!(app.create_difficulty, 3);
        assert!(app.create_allow_cheats);
        assert!(!app.create_structures);
        assert!(app.create_bonus);
        assert_eq!(app.worlds.create_world_type, saves::WORLD_TYPE_FLAT);
        assert_eq!(app.game_rules.get("keepInventory"), 1);
        assert_eq!(app.experiments_packs.len(), 1);
        assert!(app.experiments_packs[0].enabled);
        cleanup(&dir);
    }

    /// Monde Java : Delete n'ouvre même pas la confirmation (lecture seule).
    #[test]
    fn java_world_delete_asks_no_confirmation() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "java_delete",
            saves::WorldSave {
                name: "JavaDelete".into(),
                format: saves::WorldFormat::Java,
                ..saves::WorldSave::default()
            },
        );
        app.game_state = GameState::SelectWorld;
        app.world_entries = app.filtered_saves();
        let l = menu::select_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.delete);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert_eq!(
            app.game_state,
            GameState::SelectWorld,
            "pas de Confirm pour un monde Java"
        );
        assert!(
            saves::world_path(&dir).exists(),
            "le dossier Java est intact"
        );
        cleanup(&dir);
    }

    /// Monde Java : EditWorld s'ouvre en lecture seule, Save ne renomme rien.
    #[test]
    fn java_world_edit_save_is_refused() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "java_edit",
            saves::WorldSave {
                name: "JavaEdit".into(),
                format: saves::WorldFormat::Java,
                ..saves::WorldSave::default()
            },
        );
        app.game_state = GameState::SelectWorld;
        app.open_edit_world(0);
        assert!(
            app.worlds.edit_world.is_some(),
            "écran ouvert en lecture seule"
        );
        app.world_search = "Renamed".to_string();
        let l = crate::ui::screens::edit_world::edit_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.save);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(app.worlds.edit_world.is_some(), "Save ne ferme pas l'écran");
        assert_eq!(app.world_saves[0].name, "JavaEdit", "nom inchangé");
        assert!(saves::world_path(&dir).exists(), "dossier Java intact");
        cleanup(&dir);
    }

    /// Clic sur « World Type » : cycle normal → flat → … → normal.
    #[test]
    fn world_type_click_cycles() {
        let mut app = test_app();
        app.game_state = GameState::CreateWorld;
        app.create_tab = 1;
        let l = menu::create_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.world_type);
        for expected in [1, 2, 3, 4, 0] {
            app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
            assert_eq!(app.worlds.create_world_type, expected);
        }
    }

    /// GameRules : « Cancel » restaure l'état d'entrée, « Done » le conserve.
    #[test]
    fn game_rules_cancel_and_done() {
        let mut app = test_app();
        app.game_state = GameState::CreateWorld;
        app.create_tab = 2;
        let cl = menu::create_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(cl.game_rules);
        app.game_rules.set("keepInventory", 1);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::GameRules);
        assert!(app.worlds.rules_snapshot.is_some());

        // Modification puis Cancel → restauration exacte.
        app.game_rules.set("keepInventory", 0);
        app.game_rules.set("doDaylightCycle", 0);
        let gl = menu::game_rules_layout(320.0, 240.0, 1.0);
        let (kx, ky) = center(gl.cancel);
        app.on_click_worlds(kx, ky, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::CreateWorld);
        assert!(app.worlds.rules_snapshot.is_none());
        assert_eq!(app.game_rules.get("keepInventory"), 1, "Cancel restaure");
        assert_eq!(app.game_rules.get("doDaylightCycle"), 1, "Cancel restaure");

        // Réouverture, modification puis Done → conservée.
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        app.game_rules.set("doDaylightCycle", 0);
        let (dx, dy) = center(gl.done);
        app.on_click_worlds(dx, dy, 1.0, 320.0, 240.0);
        assert_eq!(app.game_rules.get("doDaylightCycle"), 0, "Done conserve");

        // Échap (keyboard.rs, hors périmètre) sort de l'écran sans Done :
        // `frame.rs` restaure alors le snapshot (comme Cancel).
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert_eq!(app.game_rules.get("doDaylightCycle"), 0, "état d'entrée");
        app.game_rules.set("doDaylightCycle", 1); // modification dans l'écran
        app.game_state = GameState::CreateWorld; // simulé : Échap
        app.update_world_screens();
        assert!(app.worlds.rules_snapshot.is_none());
        assert_eq!(
            app.game_rules.get("doDaylightCycle"),
            0,
            "Échap restaure le snapshot"
        );
    }

    /// EditWorld est modal : Échap (→ MainMenu) annule et revient à SelectWorld.
    #[test]
    fn edit_world_escape_returns_to_select_world() {
        let mut app = test_app();
        let dir = install_world_named(&mut app, &unique("Esc"), 3);
        app.game_state = GameState::SelectWorld;
        app.open_edit_world(0);
        app.game_state = GameState::MainMenu; // simulé : Échap (keyboard.rs)
        app.update_world_screens();
        assert_eq!(app.game_state, GameState::SelectWorld);
        assert!(app.worlds.edit_world.is_none());
        cleanup(&dir);
    }

    /// Double-clic sur une entrée de la liste = jouer (Vanilla < 250 ms) ;
    /// un simple clic ne fait que sélectionner.
    #[test]
    fn double_click_starts_world() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "dbl",
            saves::WorldSave {
                name: "Dbl".into(),
                seed: 42,
                world_type: saves::WORLD_TYPE_FLAT,
                ..saves::WorldSave::default()
            },
        );
        app.game_state = GameState::SelectWorld;
        app.world_entries = app.filtered_saves();
        let r = menu::select_world_entry_rect(320.0, 1.0, 0, 0.0);
        let (cx, cy) = (r[0] + r[2] - 10.0, r[1] + r[3] / 2.0);

        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert_eq!(app.world_selected, Some(0));
        assert!(app.worlds.loading.is_none(), "un simple clic sélectionne");

        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(
            app.worlds.loading.is_some(),
            "le double-clic lance le monde"
        );
        assert_eq!(
            app.game_state,
            GameState::SelectWorld,
            "chargement non bloquant"
        );
        cleanup(&dir);
    }

    /// Clic sur la vignette (32 px de large) = jouer (Vanilla).
    #[test]
    fn icon_click_starts_world() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "icon",
            saves::WorldSave {
                name: "Icon".into(),
                seed: 42,
                world_type: saves::WORLD_TYPE_FLAT,
                ..saves::WorldSave::default()
            },
        );
        app.game_state = GameState::SelectWorld;
        app.world_entries = app.filtered_saves();
        let r = menu::select_world_entry_rect(320.0, 1.0, 0, 0.0);
        app.on_click_worlds(r[0] + 8.0, r[1] + 8.0, 1.0, 320.0, 240.0);
        assert!(app.worlds.loading.is_some(), "clic sur la vignette = jouer");
        cleanup(&dir);
    }

    /// « Create New World » : réglages assemblés, `level.json` écrit avec le
    /// type de monde et les game rules, puis chargement.
    #[test]
    fn create_from_form_persists_settings() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        app.game_state = GameState::CreateWorld;
        // Nom unique : le dossier `./saves/<nom>` ne doit jamais être partagé
        // entre exécutions (le worker de chargement peut écrire après le test).
        let name = unique("FormWorld");
        app.create_name = name.clone();
        app.create_seed = "Glacier".to_string(); // non numérique → hashCode
        app.create_difficulty = 1;
        app.create_allow_cheats = true;
        app.create_structures = false;
        app.worlds.create_world_type = saves::WORLD_TYPE_FLAT;
        app.game_rules.set("keepInventory", 1);

        app.create_world_from_form();
        assert!(app.worlds.loading.is_some(), "création + chargement lancés");
        let save = &app.world_saves[app.world_selected.unwrap()];
        assert_eq!(save.name, name);
        assert_eq!(save.seed, saves::java_hash_code("Glacier") as i64);
        assert_eq!(save.difficulty, 1);
        assert!(save.allow_cheats);
        assert!(!save.generate_structures);
        assert_eq!(save.world_type, saves::WORLD_TYPE_FLAT);
        assert_eq!(save.game_rules.get("keepInventory"), Some(&1));
        assert_eq!(save.data_packs, vec!["vanilla".to_string()]);
        let dir = save.dir.clone();
        cleanup(&dir);
    }

    /// Écran Data Packs : l'activation de Bundles puis Done écrit l'ordre
    /// `DataPackConfig.Enabled` (Default basse priorité → Bundles haute).
    #[test]
    fn data_packs_done_persists_enabled_order() {
        let mut app = test_app();
        app.worlds.data_packs = vec!["vanilla".to_string()];
        menu::open_data_packs(&app.worlds.data_packs);
        app.packs_return = GameState::CreateWorld;
        app.game_state = GameState::DataPacks;
        assert!(menu::with_state_mut(|s| s.enable("bundle")).is_some());
        assert_eq!(menu::active_kind(), Some(menu::PackKind::Data));

        let l = menu::pack_selection_layout(320.0, 240.0, 1.0);
        app.on_click_worlds(l.done[0] + 1.0, l.done[1] + 1.0, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::CreateWorld);
        assert_eq!(
            app.worlds.data_packs,
            vec!["vanilla".to_string(), "bundle".to_string()]
        );
    }

    /// EditWorld → Reset Icon : supprime `icon.png`, grise le bouton ; le
    /// fichier absent à l'ouverture laisse le bouton grisé.
    #[test]
    fn edit_world_reset_icon_deletes_file_and_disables_button() {
        let mut app = test_app();
        let dir = install_world(
            &mut app,
            "reset_icon",
            saves::WorldSave {
                name: "IconWorld".into(),
                seed: 5,
                ..saves::WorldSave::default()
            },
        );
        let icon = saves::world_path(&dir).join("icon.png");
        std::fs::write(&icon, b"not-a-real-png").unwrap();
        app.game_state = GameState::SelectWorld;
        app.open_edit_world(0);
        assert!(
            app.worlds.edit_world.as_ref().unwrap().reset_icon_active,
            "actif quand icon.png existe"
        );
        let l = crate::ui::screens::edit_world::edit_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.reset_icon);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(!icon.exists(), "icon.png supprimé");
        assert!(!app.worlds.edit_world.as_ref().unwrap().reset_icon_active);
        assert!(app.worlds.edit_world.is_some(), "l'écran reste ouvert");
        // Un second clic (bouton grisé) est sans effet ; réouverture = grisé.
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        app.close_edit_world();
        app.open_edit_world(0);
        assert!(!app.worlds.edit_world.as_ref().unwrap().reset_icon_active);
        cleanup(&dir);
    }

    /// Customize (superflat) : CreateFlatWorldScreen → suppression de couche,
    /// Presets (Use Preset désert) → Done applique au contexte de création et
    /// persiste dans `level.json`.
    #[test]
    fn create_world_flat_customize_flow() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::ui::screens::flat_world::{
            flat_preset_layout, flat_world_layout, FlatLayerInfo,
        };
        let mut app = test_app();
        app.reset_create_world();
        app.game_state = GameState::CreateWorld;
        app.create_tab = 1;
        app.worlds.create_world_type = saves::WORLD_TYPE_FLAT;
        let cl = menu::create_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(cl.customize);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_flat_editor.is_some());
        let fl = flat_world_layout(320.0, 240.0, 1.0);

        // Sélection de la ligne 0 (grass_block, couche du haut) puis Remove.
        app.on_click_worlds(60.0, 50.0, 1.0, 320.0, 240.0);
        assert_eq!(
            app.worlds.create_flat_editor.as_ref().unwrap().selected_row,
            Some(0)
        );
        let (rx, ry) = center(fl.remove);
        app.on_click_worlds(rx, ry, 1.0, 320.0, 240.0);
        let editor = app.worlds.create_flat_editor.as_ref().unwrap();
        // 3 entrées par défaut (grass/dirt/bedrock) − 1 = 2.
        assert_eq!(editor.rows(), 2);
        assert_eq!(
            editor.layer_at_row(0).unwrap().block,
            "minecraft:dirt"
        );

        // Presets → sélection du désert (index 6), puis Use Preset.
        let (px, py) = center(fl.presets);
        app.on_click_worlds(px, py, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_flat_presets.is_some());
        let pl = flat_preset_layout(320.0, 240.0, 1.0);
        // Défilement de 48 px : ligne 6 à top = 80+4−48+144 = 180.
        app.worlds.create_flat_presets.as_mut().unwrap().scroll = 48.0;
        app.on_click_worlds(60.0, 190.0, 1.0, 320.0, 240.0);
        assert_eq!(
            app.worlds.create_flat_presets.as_ref().unwrap().selected,
            Some(6)
        );
        assert!(app
            .worlds
            .create_flat_presets
            .as_ref()
            .unwrap()
            .export
            .contains("minecraft:desert"));
        // Le clic liste ne doit pas atteindre les boutons sous-jacents.
        assert!(app.worlds.create_flat_editor.is_some());
        let (sx, sy) = center(pl.select);
        app.on_click_worlds(sx, sy, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_flat_presets.is_none());
        let editor = app.worlds.create_flat_editor.as_ref().unwrap();
        assert_eq!(editor.generator.biome, "minecraft:desert");
        assert_eq!(
            editor.generator.layers,
            vec![
                FlatLayerInfo::new(1, "minecraft:bedrock"),
                FlatLayerInfo::new(3, "minecraft:stone"),
                FlatLayerInfo::new(52, "minecraft:sandstone"),
                FlatLayerInfo::new(8, "minecraft:sand"),
            ]
        );

        // Done : applique au contexte CreateWorld et ferme l'éditeur.
        let (dx, dy) = center(fl.done);
        app.on_click_worlds(dx, dy, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_flat_editor.is_none());
        let applied = app.worlds.create_flat_settings.as_ref().unwrap();
        assert_eq!(applied.biome, "minecraft:desert");
        assert_eq!(applied.layers.len(), 4);
        assert!(applied.features);

        // Création : les réglages personnalisés sont écrits dans `level.json`.
        let name = unique("FlatCustom");
        app.create_name = name.clone();
        app.create_world_from_form();
        let save = &app.world_saves[app.world_selected.unwrap()];
        assert_eq!(save.world_type, saves::WORLD_TYPE_FLAT);
        let flat = save.flat_settings.as_ref().expect("flat_settings persistés");
        assert_eq!(flat.biome, "minecraft:desert");
        assert_eq!(flat.layers.len(), 4);
        let dir = save.dir.clone();
        let json = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            raw["flat_settings"]["layers"][0]["block"],
            "minecraft:bedrock"
        );
        cleanup(&dir);
    }

    /// Customize (superflat) : Cancel n'applique rien ; le cycle de type de
    /// monde réinitialise les personnalisations (`setWorldType`).
    #[test]
    fn create_world_flat_cancel_and_type_reset() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::ui::screens::flat_world::flat_world_layout;
        let mut app = test_app();
        app.reset_create_world();
        app.game_state = GameState::CreateWorld;
        app.create_tab = 1;
        app.worlds.create_world_type = saves::WORLD_TYPE_FLAT;
        app.open_preset_editor();
        let fl = flat_world_layout(320.0, 240.0, 1.0);
        // Retire la ligne 0 puis Cancel : le générateur appliqué reste None.
        app.on_click_worlds(60.0, 50.0, 1.0, 320.0, 240.0);
        let (rx, ry) = center(fl.remove);
        app.on_click_worlds(rx, ry, 1.0, 320.0, 240.0);
        let (cx, cy) = center(fl.cancel);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_flat_editor.is_none());
        assert!(app.worlds.create_flat_settings.is_none());

        // Une personnalisation appliquée est effacée par le cycle de type.
        let mut applied = crate::ui::screens::flat_world::default_flat_settings();
        applied.biome = "minecraft:desert".to_string();
        app.worlds.create_flat_settings = Some(applied);
        let cl = menu::create_world_layout(320.0, 240.0, 1.0);
        let (wx, wy) = center(cl.world_type);
        app.on_click_worlds(wx, wy, 1.0, 320.0, 240.0);
        assert_ne!(app.worlds.create_world_type, saves::WORLD_TYPE_FLAT);
        assert!(app.worlds.create_flat_settings.is_none());
    }

    /// Customize (biome unique) : CreateBuffetWorldScreen, sélection d'un biome,
    /// Done applique ; Cancel n'applique pas ; persistance dans `level.json`.
    #[test]
    fn create_world_single_biome_customize_flow() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::ui::screens::single_biome::{
            biome_index, single_biome_layout,
        };
        let mut app = test_app();
        app.reset_create_world();
        app.game_state = GameState::CreateWorld;
        app.create_tab = 1;
        app.worlds.create_world_type = 4;
        let cl = menu::create_world_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(cl.customize);
        app.on_click_worlds(cx, cy, 1.0, 320.0, 240.0);
        let state = app.worlds.create_biome_editor.as_ref().unwrap();
        assert_eq!(state.biome, "minecraft:plains");
        assert_eq!(state.selected, biome_index("minecraft:plains"));

        // Clic sur la ligne 14 (Desert) après défilement pour l'amener visible.
        let scroll = 16.0 * 10.0;
        app.worlds.create_biome_editor.as_mut().unwrap().scroll = scroll;
        // top = 40 + 4 - 160 + 14*16 = 108.
        app.on_click_worlds(60.0, 110.0, 1.0, 320.0, 240.0);
        let state = app.worlds.create_biome_editor.as_ref().unwrap();
        assert_eq!(state.selected, Some(14));
        assert_eq!(state.biome, "minecraft:desert");

        let bl = single_biome_layout(320.0, 240.0, 1.0);
        let (dx, dy) = center(bl.done);
        app.on_click_worlds(dx, dy, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_biome_editor.is_none());
        assert_eq!(app.worlds.create_biome.as_deref(), Some("minecraft:desert"));

        let name = unique("BiomeCustom");
        app.create_name = name.clone();
        app.create_world_from_form();
        let save = &app.world_saves[app.world_selected.unwrap()];
        assert_eq!(save.world_type, 4);
        assert_eq!(save.single_biome.as_deref(), Some("minecraft:desert"));
        let dir = save.dir.clone();
        cleanup(&dir);

        // Cancel sur un nouvel écran : aucune modification du biome appliqué.
        // Le chargement lancé par `create_world_from_form` bloque les clics
        // (`GenericDirtMessageScreen.shouldCloseOnEsc = false`).
        app.worlds.loading = None;
        app.reset_create_world();
        app.worlds.create_world_type = 4;
        app.game_state = GameState::CreateWorld;
        app.open_preset_editor();
        let (cx2, cy2) = center(single_biome_layout(320.0, 240.0, 1.0).cancel);
        app.on_click_worlds(cx2, cy2, 1.0, 320.0, 240.0);
        assert!(app.worlds.create_biome_editor.is_none());
        assert!(app.worlds.create_biome.is_none());
    }

    /// Créer un monde qui porte le nom d'un monde existant ne l'écrase pas :
    /// le dossier reçoit « X (1) » (`FileUtil.findAvailableName`).
    #[test]
    fn create_never_overwrites_existing_world() {
        let mut app = test_app();
        let name = unique("Dupe");
        let dir = install_world_named(&mut app, &name, 1);
        app.game_state = GameState::CreateWorld;
        app.create_name = name.clone();
        app.create_seed = "2".to_string();
        app.worlds.create_world_type = saves::WORLD_TYPE_FLAT;
        app.create_world_from_form();

        let expected_dir = format!("{name} (1)");
        let created = app
            .world_saves
            .iter()
            .find(|s| s.dir == expected_dir)
            .unwrap_or_else(|| panic!("dossier « {expected_dir} »"));
        assert_eq!(created.name, name);
        assert_eq!(created.seed, 2, "nouveau monde avec la nouvelle graine");
        assert!(
            saves::world_path(&dir).exists(),
            "le monde existant est intact"
        );
        let original: saves::WorldSave = serde_json::from_str(
            &std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(original.seed, 1, "graine d'origine inchangée");
        cleanup(&dir);
        cleanup(&expected_dir);
    }
}

