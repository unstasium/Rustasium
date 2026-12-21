//! Page « Mods » : recherche Modrinth/CurseForge, versions compatibles,
//! installation et gestion du contenu local (mods, resourcepacks, shaders).

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{
    LoaderChoice, LocalModView, LocalPackView, ModSearchItem, ModsKind, ModsSource, ModsTab,
    ToastKind,
};
use crate::ui::{card, page_header, section, ERROR, INFO, MUTED, SUCCESS, WARNING};

/// Action différée pour éviter d'emprunter `self.state` deux fois.
enum ModsAction {
    Search,
    Install(ModSearchItem, Option<String>),
    LoadVersions(ModSearchItem),
    HideVersions,
    UpdateTracked,
    RefreshLocal,
    LocalToggle(ModsKind, String, bool),
    LocalDelete(ModsKind, String),
}

impl LauncherApp {
    /// Contenu de la page Mods de l'instance sélectionnée.
    pub fn mods_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let Some(summary) = self.state.selected_instance().cloned() else {
            page_header(ui, tr.t("page_mods"), None);
            card(ui, |ui| ui.label(tr.t("mods_no_instance")));
            return;
        };
        let loader = LoaderChoice::from_instance(&self.instance.loader).mods_loader();
        let game_version = self.instance.effective_version();
        let curseforge_enabled = self.settings.curseforge_enabled()
            || launcher_core::mods::curseforge::CurseForgeClient::is_available(&self.settings);
        let mut actions: Vec<ModsAction> = Vec::new();

        page_header(ui, tr.t("page_mods"), Some(&summary.subtitle()));
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    self.state.mods.tab == ModsTab::Search,
                    tr.t("mods_tab_search"),
                )
                .clicked()
            {
                self.state.mods.tab = ModsTab::Search;
            }
            if ui
                .selectable_label(
                    self.state.mods.tab == ModsTab::Local,
                    tr.t("mods_tab_local"),
                )
                .clicked()
            {
                self.state.mods.tab = ModsTab::Local;
            }
            ui.separator();
            let instance_loader = loader
                .map(|loader| loader.as_str().to_string())
                .unwrap_or_else(|| "vanilla".to_string());
            ui.label(
                RichText::new(format!("{} · {}", game_version, instance_loader))
                    .small()
                    .color(MUTED()),
            );
            if self.state.mods.local_busy {
                ui.spinner();
            }
        });
        ui.separator();

        match self.state.mods.tab {
            ModsTab::Search => {
                ui.horizontal(|ui| {
                    ui.label(tr.t("mods_source"));
                    egui::ComboBox::from_id_salt("mods-source")
                        .selected_text(self.state.mods.source.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.state.mods.source,
                                ModsSource::Modrinth,
                                ModsSource::Modrinth.label(),
                            );
                            ui.selectable_value(
                                &mut self.state.mods.source,
                                ModsSource::CurseForge,
                                ModsSource::CurseForge.label(),
                            );
                        });
                    ui.label(tr.t("mods_kind"));
                    egui::ComboBox::from_id_salt("mods-kind")
                        .selected_text(self.state.mods.kind.label())
                        .show_ui(ui, |ui| {
                            for kind in ModsKind::ALL {
                                ui.selectable_value(&mut self.state.mods.kind, kind, kind.label());
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.state.mods.busy && loader.is_some(),
                                egui::Button::new(tr.t("mods_update_all")),
                            )
                            .on_disabled_hover_text(tr.t("mods_no_loader"))
                            .clicked()
                        {
                            actions.push(ModsAction::UpdateTracked);
                        }
                        if ui
                            .add_enabled(!self.state.mods.busy, egui::Button::new("⟳"))
                            .on_hover_text(tr.t("mods_refresh"))
                            .clicked()
                        {
                            actions.push(ModsAction::RefreshLocal);
                        }
                    });
                });

                if self.state.mods.source == ModsSource::CurseForge && !curseforge_enabled {
                    ui.colored_label(WARNING(), tr.t("mods_curseforge_disabled"));
                }

                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.state.mods.search)
                            .desired_width(ui.available_width() - 130.0)
                            .hint_text(tr.t("mods_search_hint")),
                    );
                    let submitted = response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if ui
                        .add_enabled(
                            !self.state.mods.busy,
                            egui::Button::new(tr.t("mods_search")),
                        )
                        .clicked()
                        || submitted
                    {
                        actions.push(ModsAction::Search);
                    }
                });

                if self.state.mods.busy {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr.t("mods_searching"));
                    });
                }
                if let Some(error) = &self.state.mods.error {
                    ui.colored_label(ERROR(), error);
                }

                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("mods-search-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.state.mods.results.is_empty() && !self.state.mods.busy {
                            ui.label(RichText::new(tr.t("mods_empty_results")).color(MUTED()));
                        }
                        let results = self.state.mods.results.clone();
                        for item in results {
                            card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&item.title).strong().color(INFO()));
                                    let downloads = tr
                                        .t("mods_downloads")
                                        .replace("{count}", &item.downloads.to_string());
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {}",
                                            item.source.label(),
                                            downloads
                                        ))
                                        .small()
                                        .color(MUTED()),
                                    );
                                    if !item.loaders.is_empty() {
                                        ui.label(
                                            RichText::new(item.loaders.join(", "))
                                                .small()
                                                .color(MUTED()),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.state.mods.busy,
                                                    egui::Button::new(tr.t("mods_install")),
                                                )
                                                .clicked()
                                            {
                                                actions
                                                    .push(ModsAction::Install(item.clone(), None));
                                            }
                                            let selected = self.state.mods.versions_for.as_deref()
                                                == Some(item.id.as_str());
                                            let label = if selected {
                                                tr.t("mods_hide_versions")
                                            } else {
                                                tr.t("mods_versions")
                                            };
                                            if ui
                                                .add_enabled(
                                                    !self.state.mods.busy,
                                                    egui::Button::new(label),
                                                )
                                                .clicked()
                                            {
                                                if selected {
                                                    actions.push(ModsAction::HideVersions);
                                                } else {
                                                    actions.push(ModsAction::LoadVersions(
                                                        item.clone(),
                                                    ));
                                                }
                                            }
                                        },
                                    );
                                });
                                ui.label(RichText::new(&item.description).small());
                                if !item.versions.is_empty() {
                                    let versions = item
                                        .versions
                                        .iter()
                                        .take(8)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    let versions_label =
                                        tr.t("mods_mc_versions").replace("{versions}", &versions);
                                    ui.label(RichText::new(versions_label).small().color(MUTED()));
                                }

                                if self.state.mods.versions_for.as_deref() == Some(item.id.as_str())
                                {
                                    section(ui, tr.t("mods_compatible_versions"));
                                    if self.state.mods.versions.is_empty() {
                                        ui.label(
                                            RichText::new(tr.t("mods_no_compatible_version"))
                                                .small()
                                                .color(MUTED()),
                                        );
                                    }
                                    for version in self.state.mods.versions.clone() {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&version.version_number).strong(),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    version.channel, version.name
                                                ))
                                                .small()
                                                .color(MUTED()),
                                            );
                                            if let Some(date) = &version.date {
                                                ui.label(RichText::new(date).small().color(MUTED()));
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.state.mods.busy,
                                                            egui::Button::new(
                                                                tr.t("mods_install_version"),
                                                            ),
                                                        )
                                                        .clicked()
                                                    {
                                                        actions.push(ModsAction::Install(
                                                            item.clone(),
                                                            Some(version.id.clone()),
                                                        ));
                                                    }
                                                },
                                            );
                                        });
                                    }
                                }
                            });
                        }
                    });
            }
            ModsTab::Local => {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.state.mods.local_busy,
                            egui::Button::new(tr.t("mods_refresh")),
                        )
                        .clicked()
                    {
                        actions.push(ModsAction::RefreshLocal);
                    }
                    if let Some(error) = &self.state.mods.error {
                        ui.colored_label(ERROR(), error);
                    }
                });
                if !self.state.mods.status.is_empty() {
                    ui.colored_label(SUCCESS(), &self.state.mods.status);
                }
                egui::ScrollArea::vertical()
                    .id_salt("mods-local-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        section(ui, tr.t("mods_local_mods"));
                        card(ui, |ui| {
                            if self.state.mods.local.mods.is_empty() {
                                ui.label(RichText::new(tr.t("mods_local_empty")).color(MUTED()));
                            }
                            for item in self.state.mods.local.mods.clone() {
                                local_mod_row(ui, &item, &mut actions, tr);
                            }
                        });
                        section(ui, tr.t("mods_local_resourcepacks"));
                        card(ui, |ui| {
                            if self.state.mods.local.resourcepacks.is_empty() {
                                ui.label(RichText::new(tr.t("mods_local_empty")).color(MUTED()));
                            }
                            for pack in self.state.mods.local.resourcepacks.clone() {
                                local_pack_row(ui, &pack, ModsKind::ResourcePack, &mut actions, tr);
                            }
                        });
                        section(ui, tr.t("mods_local_shaderpacks"));
                        card(ui, |ui| {
                            if self.state.mods.local.shaderpacks.is_empty() {
                                ui.label(RichText::new(tr.t("mods_local_empty")).color(MUTED()));
                            }
                            for pack in self.state.mods.local.shaderpacks.clone() {
                                local_pack_row(ui, &pack, ModsKind::Shader, &mut actions, tr);
                            }
                        });
                    });
            }
        }

        if let Some(error) = &self.state.mods.error {
            ui.add_space(4.0);
            ui.colored_label(ERROR(), error);
        }
        if !self.state.mods.status.is_empty() {
            ui.label(
                RichText::new(&self.state.mods.status)
                    .small()
                    .color(SUCCESS()),
            );
        }

        for action in actions {
            match action {
                ModsAction::Search => self.start_mod_search(),
                ModsAction::Install(item, version) => self.install_mod_item(&item, version),
                ModsAction::LoadVersions(item) => self.load_mod_versions(&item),
                ModsAction::HideVersions => {
                    self.state.mods.versions_for = None;
                    self.state.mods.versions.clear();
                }
                ModsAction::UpdateTracked => self.update_tracked_mods(),
                ModsAction::RefreshLocal => self.scan_local_mods(),
                ModsAction::LocalToggle(kind, file, enabled) => {
                    self.local_mod_action(kind, file, Some(enabled))
                }
                ModsAction::LocalDelete(kind, file) => self.local_mod_action(kind, file, None),
            }
        }
    }

    /// Lance une recherche dans la source sélectionnée.
    pub fn start_mod_search(&mut self) {
        if self.state.mods.busy {
            return;
        }
        self.state.mods.busy = true;
        self.state.mods.error = None;
        self.state.mods.status.clear();
        self.state.mods.results.clear();
        self.state.mods.versions_for = None;
        self.state.mods.versions.clear();
        let source = self.state.mods.source;
        let kind = self.state.mods.kind;
        let loader = LoaderChoice::from_instance(&self.instance.loader).mods_loader();
        let loader = if kind == ModsKind::Mod { loader } else { None };
        if source == ModsSource::CurseForge && self.settings.curseforge_api_key.trim().is_empty() {
            // Le cœur peut aussi lire MCRS_CURSEFORGE_API_KEY.
            if launcher_core::mods::curseforge::CurseForgeClient::api_key_from_env().is_none() {
                self.state.mods.busy = false;
                self.state.mods.error = Some(self.tr.t("mods_curseforge_disabled").to_string());
                return;
            }
        }
        self.backend.search_mods(
            self.instance.effective_version(),
            source,
            kind,
            self.state.mods.search.clone(),
            loader,
            self.settings.curseforge_api_key.clone(),
        );
    }

    /// Charge les versions compatibles du projet sélectionné.
    pub fn load_mod_versions(&mut self, item: &ModSearchItem) {
        self.state.mods.busy = true;
        self.state.mods.error = None;
        self.state.mods.versions.clear();
        let loader = LoaderChoice::from_instance(&self.instance.loader).mods_loader();
        let loader = if self.state.mods.kind == ModsKind::Mod {
            loader
        } else {
            None
        };
        self.backend.load_mod_versions(
            item.id.clone(),
            self.instance.effective_version(),
            item.source,
            self.state.mods.kind,
            loader,
            self.settings.curseforge_api_key.clone(),
        );
    }

    /// Installe un projet (dernière version compatible ou version choisie).
    pub fn install_mod_item(&mut self, item: &ModSearchItem, version_id: Option<String>) {
        self.state.mods.busy = true;
        self.state.mods.error = None;
        self.state.mods.status.clear();
        let loader = LoaderChoice::from_instance(&self.instance.loader).mods_loader();
        let loader = if self.state.mods.kind == ModsKind::Mod {
            loader
        } else {
            None
        };
        self.backend.install_mod(
            self.instance.game_dir(&self.paths),
            self.instance.effective_version(),
            item.source,
            self.state.mods.kind,
            item.id.clone(),
            version_id,
            loader,
            self.settings.curseforge_api_key.clone(),
        );
    }

    /// Met à jour les mods Modrinth suivis dans le lockfile.
    pub fn update_tracked_mods(&mut self) {
        let Some(loader) = LoaderChoice::from_instance(&self.instance.loader).mods_loader() else {
            self.toast(ToastKind::Warning, self.tr.t("mods_no_loader"));
            return;
        };
        self.state.mods.busy = true;
        self.state.mods.error = None;
        self.backend.update_mods(
            self.instance.game_dir(&self.paths),
            self.instance.effective_version(),
            loader,
        );
    }

    /// Active/désactive ou supprime une entrée locale.
    pub fn local_mod_action(&mut self, kind: ModsKind, file_name: String, enabled: Option<bool>) {
        self.state.mods.local_busy = true;
        self.backend.local_mod_action(
            self.instance.game_dir(&self.paths),
            kind,
            file_name,
            enabled,
        );
    }
}

fn local_mod_row(
    ui: &mut egui::Ui,
    item: &LocalModView,
    actions: &mut Vec<ModsAction>,
    tr: crate::i18n::Tr,
) {
    ui.horizontal(|ui| {
        let mut enabled = item.enabled;
        if ui.checkbox(&mut enabled, "").changed() {
            actions.push(ModsAction::LocalToggle(
                ModsKind::Mod,
                item.file_name.clone(),
                enabled,
            ));
        }
        ui.label(RichText::new(&item.name).strong());
        if let Some(version) = &item.version {
            ui.label(RichText::new(version).small().color(MUTED()));
        }
        if !item.enabled {
            ui.label(RichText::new(tr.t("mods_disabled")).small().color(WARNING()));
        }
        ui.label(RichText::new(&item.file_name).small().color(MUTED()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("🗑").on_hover_text("Supprimer").clicked() {
                actions.push(ModsAction::LocalDelete(
                    ModsKind::Mod,
                    item.file_name.clone(),
                ));
            }
        });
    });
}

fn local_pack_row(
    ui: &mut egui::Ui,
    pack: &LocalPackView,
    kind: ModsKind,
    actions: &mut Vec<ModsAction>,
    tr: crate::i18n::Tr,
) {
    ui.horizontal(|ui| {
        let mut enabled = pack.enabled;
        if ui.checkbox(&mut enabled, "").changed() {
            actions.push(ModsAction::LocalToggle(kind, pack.name.clone(), enabled));
        }
        ui.label(&pack.name);
        if !pack.enabled {
            ui.label(RichText::new(tr.t("mods_disabled")).small().color(WARNING()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("🗑").on_hover_text("Supprimer").clicked() {
                actions.push(ModsAction::LocalDelete(kind, pack.name.clone()));
            }
        });
    });
}
