//! Fenêtre d'édition d'instance (`InstanceWindow` Prism) : `PageContainer`
//! avec liste verticale d'icônes à gauche, pages à droite et boutons
//! Aide / Lancer (ou Redémarrer) / Forcer la fermeture / Fermer en bas.

use egui::{Color32, RichText};

use crate::app::LauncherApp;
use crate::state::{LocalPackView, LogLevel, ModsKind, Page};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{ALTERNATE, BASE, MUTED};

struct NavPage {
    page: Page,
    icon: Icon,
}

impl LauncherApp {
    /// Pages du `InstancePageProvider` Prism, dans l'ordre officiel.
    fn instance_pages(&self) -> Vec<NavPage> {
        let mut pages = vec![
            NavPage { page: Page::Logs, icon: Icon::Logs },
            NavPage { page: Page::Overview, icon: Icon::Version },
        ];
        if self.instance.managed_pack.is_some() {
            pages.push(NavPage { page: Page::ManagedPack, icon: Icon::ManagedPack });
        }
        pages.extend([
            NavPage { page: Page::Mods, icon: Icon::Mods },
            NavPage { page: Page::ResourcePacks, icon: Icon::ResourcePacks },
            NavPage { page: Page::ShaderPacks, icon: Icon::ShaderPacks },
            NavPage { page: Page::Notes, icon: Icon::Notes },
            NavPage { page: Page::Backups, icon: Icon::Worlds },
            NavPage { page: Page::Servers, icon: Icon::Servers },
            NavPage { page: Page::Screenshots, icon: Icon::Screenshots },
            NavPage { page: Page::GameOptions, icon: Icon::GameOptions },
            NavPage { page: Page::InstanceSettings, icon: Icon::Settings },
            NavPage { page: Page::OtherLogs, icon: Icon::OtherLogs },
        ]);
        pages
    }

    /// Affiche la fenêtre d'édition Prism si elle est ouverte.
    pub fn instance_window(&mut self, ctx: &egui::Context) {
        if !self.instance_window_open {
            return;
        }
        let Some(summary) = self.state.selected_instance().cloned() else {
            self.instance_window_open = false;
            return;
        };
        let tr = self.tr;
        let title = tr
            .t("prism_instance_window")
            .replace("{name}", &summary.name);
        let mut open = true;
        let mut close_requested = false;
        let mut launch = false;
        let mut stop = false;
        let mut restart = false;
        let mut open_help = false;
        let mut new_page: Option<Page> = None;
        let pages = self.instance_pages();
        let current = self.state.page;

        egui::Window::new(title)
            .id(egui::Id::new("prism-instance-window"))
            .open(&mut open)
            .default_size([860.0, 540.0])
            .min_size([620.0, 400.0])
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .resizable(true)
            .collapsible(false)
            .frame(
                egui::Frame::new()
                    .fill(BASE())
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ctx, |ui| {
                let total_h = ui.available_height();
                let body_h = (total_h - 42.0).clamp(260.0, 430.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), body_h),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Liste verticale des pages (PageContainer).
                    egui::Frame::new()
                        .fill(crate::ui::PANEL())
                        .inner_margin(egui::Margin::symmetric(4, 6))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(186.0);
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            egui::ScrollArea::vertical()
                                .id_salt("instance-pages-nav")
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for entry in &pages {
                                        let label = tr.t(entry.page.prism_label_key());
                                        let active = current == entry.page;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 30.0),
                                            egui::Sense::click(),
                                        );
                                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                        let painter = ui.painter();
                                        if active {
                                            painter.rect_filled(
                                                rect,
                                                egui::CornerRadius::same(2),
                                                crate::ui::ACCENT().gamma_multiply(0.28),
                                            );
                                        } else if resp.hovered() {
                                            painter.rect_filled(
                                                rect,
                                                egui::CornerRadius::same(2),
                                                crate::ui::SURFACE_HOVER(),
                                            );
                                        }
                                        let icon_rect = egui::Rect::from_center_size(
                                            egui::pos2(rect.left() + 17.0, rect.center().y),
                                            egui::vec2(17.0, 17.0),
                                        );
                                        prism_icons::paint(
                                            painter,
                                            icon_rect,
                                            entry.icon,
                                            if active { crate::ui::ACCENT() } else { crate::ui::TEXT() },
                                        );
                                        painter.text(
                                            egui::pos2(rect.left() + 34.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            label,
                                            egui::FontId::proportional(12.5),
                                            crate::ui::TEXT(),
                                        );
                                        if resp.clicked() && !active {
                                            new_page = Some(entry.page);
                                        }
                                    }
                                });
                            });
                        });

                    // Contenu de la page + en-tête PageContainer.
                    egui::Frame::new()
                        .fill(BASE())
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_min_width((ui.available_width()).max(420.0));
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(tr.t(current.prism_label_key()))
                                        .size(16.0)
                                        .strong()
                                        .color(crate::ui::TEXT()),
                                );
                            });
                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt(("instance-page-scroll", current as u8))
                                .max_height(body_h - 34.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    self.instance_page_content(ui, current);
                                });
                            });
                        });
                    },
                );

                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    if ui.button(tr.t("prism_help")).clicked() {
                        open_help = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.0);
                        if ui.button(tr.t("prism_close")).clicked() {
                            close_requested = true;
                        }
                        let active = self.state.phase.is_active();
                        if ui
                            .add_enabled(active, egui::Button::new(tr.t("prism_kill")))
                            .clicked()
                        {
                            stop = true;
                        }
                        if active {
                            if ui.button(tr.t("prism_restart")).clicked() {
                                restart = true;
                            }
                        } else {
                            let resp = ui
                                .add_enabled(
                                    true,
                                    egui::Button::new(
                                        RichText::new(tr.t("prism_launch")).strong(),
                                    ),
                                )
                                .on_hover_text("Lancer l'instance");
                            if resp.clicked() {
                                launch = true;
                            }
                        }
                    });
                });
            });

        if let Some(page) = new_page {
            if self.state.page == Page::Notes {
                self.instance_draft.notes = self.state.instance_notes.clone();
                self.save_instance_quiet();
            }
            self.state.page = page;
            self.resource_filter.clear();
            self.resource_selected = None;
            if page == Page::OtherLogs {
                self.selected_log_file = None;
            }
        }
        if open_help {
            ctx.open_url(egui::OpenUrl::new_tab("https://prismlauncher.org/wiki/getting-started/"));
        }
        if close_requested || !open {
            self.close_instance_window();
        }
        if launch {
            self.launch();
        }
        if stop {
            self.restart_after_stop = false;
            self.backend.stop_game();
            self.state.set_stopping();
        }
        if restart {
            self.restart_after_stop = true;
            self.backend.stop_game();
            self.state.set_stopping();
        }
    }

    fn instance_page_content(&mut self, ui: &mut egui::Ui, page: Page) {
        match page {
            Page::Logs => self.prism_log_page(ui),
            Page::Overview => self.prism_version_page(ui),
            Page::ManagedPack => self.prism_managed_pack_page(ui),
            Page::Mods => self.prism_resource_page(ui, ModsKind::Mod),
            Page::ResourcePacks => self.prism_resource_page(ui, ModsKind::ResourcePack),
            Page::ShaderPacks => self.prism_resource_page(ui, ModsKind::Shader),
            Page::Notes => self.prism_notes_page(ui),
            Page::Backups => self.backups_page(ui),
            Page::Servers => self.servers_page(ui),
            Page::Screenshots => self.screenshots_page(ui),
            Page::GameOptions => self.game_options_page(ui),
            Page::InstanceSettings => self.instance_settings_page(ui),
            Page::OtherLogs => self.prism_other_logs_page(ui),
            Page::Instances => self.instances_page(ui),
            Page::Accounts => self.accounts_page(ui),
            Page::Settings => self.settings_page(ui),
            Page::Java => self.java_page(ui),
            Page::About => self.about_page(ui),
        }
    }

    // ── Journal (`LogPage`) ────────────────────────────────────────────────
    fn prism_log_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut clear = false;
        let mut copy = false;
        let mut scroll_bottom = false;
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.state.console.autoscroll, tr.t("prism_keep_updating"));
            ui.checkbox(&mut self.log_wrap, tr.t("prism_wrap_lines"));
            ui.checkbox(&mut self.log_colorize, tr.t("prism_color_lines"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr.t("prism_clear")).clicked() {
                    clear = true;
                }
                if ui
                    .add_enabled(false, egui::Button::new(tr.t("prism_upload_log")))
                    .on_disabled_hover_text("Téléversement indisponible hors ligne")
                    .clicked()
                {}
                if ui.button(tr.t("prism_copy_log")).clicked() {
                    copy = true;
                }
            });
        });
        ui.add_space(4.0);
        let available = ui.available_height() - 72.0;
        let log_bg = if crate::ui::theme::is_light() {
            Color32::from_rgb(0xf7, 0xf8, 0xfa)
        } else {
            Color32::from_rgb(0x1a, 0x1a, 0x1a)
        };
        let wrap = self.log_wrap;
        let colorize = self.log_colorize;
        egui::Frame::new()
            .fill(log_bg)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_min_height(available.max(80.0));
                ui.set_max_height(available.max(80.0));
                let filter = self.log_search.trim().to_lowercase();
                let autoscroll = self.state.console.autoscroll;
                let scroll = if wrap {
                    egui::ScrollArea::vertical()
                } else {
                    egui::ScrollArea::both()
                };
                scroll
                    .id_salt("prism-log-scroll")
                    .auto_shrink([false, false])
                    .stick_to_bottom(autoscroll)
                    .show(ui, |ui| {
                        for line in self.state.console.iter() {
                            if !filter.is_empty() && !line.text.to_lowercase().contains(&filter) {
                                continue;
                            }
                            let color = if !colorize {
                                crate::ui::TEXT()
                            } else {
                                match line.level {
                                    LogLevel::Info => crate::ui::TEXT(),
                                    LogLevel::Warn => crate::ui::WARNING(),
                                    LogLevel::Error => crate::ui::ERROR(),
                                    LogLevel::System => crate::ui::SUCCESS(),
                                }
                            };
                            let label = egui::Label::new(
                                RichText::new(&line.text)
                                    .monospace()
                                    .size(11.5)
                                    .color(color),
                            );
                            if wrap {
                                ui.add(label);
                            } else {
                                ui.add(label.extend());
                            }
                        }
                    });
            });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.log_search)
                    .hint_text(tr.t("prism_search"))
                    .desired_width(280.0),
            );
            if ui.button(tr.t("prism_find")).clicked() {
                self.state.console.autoscroll = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr.t("prism_bottom")).clicked() {
                    scroll_bottom = true;
                }
            });
        });
        if clear {
            self.state.console.clear();
        }
        if copy {
            let text: String = self
                .state
                .console
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            ui.ctx().copy_text(text);
        }
        if scroll_bottom {
            self.state.console.autoscroll = true;
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    }

    // ── Version (`VersionPage` simplifiée mais même structure) ────────────
    fn prism_version_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut apply_version = false;
        let mut apply_loader = false;
        let mut open_mc = false;
        let mut reload = false;
        let mut launch = false;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_min_width((ui.available_width() - 130.0).max(280.0));
                egui::ScrollArea::vertical()
                    .id_salt("version-components")
                    .max_height(240.0)
                    .show(ui, |ui| {
                        egui::Grid::new("version-table")
                            .num_columns(3)
                            .spacing([12.0, 4.0])
                            .striped(true)
                            .show(ui, |ui| {
                                ui.label(RichText::new("Nom").strong());
                                ui.label(RichText::new("Version").strong());
                                ui.label(RichText::new("Type").strong());
                                ui.end_row();
                                ui.label(tr.t("prism_version_minecraft"));
                                ui.label(&self.instance.effective_version());
                                ui.label("Release");
                                ui.end_row();
                                if let Some((kind, ver)) =
                                    launcher_core::loader::parse_instance_loader(&self.instance.loader)
                                {
                                    ui.label(format!("{:?}", kind));
                                    ui.label(ver);
                                    ui.label("Mod Loader");
                                    ui.end_row();
                                }
                                ui.label("Java");
                                if let Some(java) = &self.state.java {
                                    ui.label(
                                        java.major
                                            .map(|m| m.to_string())
                                            .unwrap_or_else(|| "?".into()),
                                    );
                                } else {
                                    ui.label("Automatique");
                                }
                                ui.label("Runtime");
                                ui.end_row();
                            });
                    });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(RichText::new(tr.t("prism_change_version")).strong());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.version_draft)
                            .desired_width(120.0)
                            .hint_text("1.20.1"),
                    );
                    if ui.button(tr.t("prism_change_version")).clicked() {
                        apply_version = true;
                    }
                    if ui.button(tr.t("prism_reload")).clicked() {
                        reload = true;
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(tr.t("prism_install_loader")).strong());
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("prism-version-loader")
                        .selected_text(self.loader_choice.label())
                        .show_ui(ui, |ui| {
                            for choice in crate::state::LoaderChoice::ALL {
                                ui.selectable_value(
                                    &mut self.loader_choice,
                                    choice,
                                    choice.label(),
                                );
                            }
                        });
                    if self.loader_choice != crate::state::LoaderChoice::Vanilla {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.loader_version_draft)
                                .desired_width(120.0)
                                .hint_text(tr.t("loader_version_hint")),
                        );
                    }
                    if ui
                        .add_enabled(!self.loader_busy, egui::Button::new(tr.t("prism_install_loader")))
                        .clicked()
                    {
                        apply_loader = true;
                    }
                    if self.loader_busy {
                        ui.spinner();
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "État actuel : {} · {}",
                        self.instance.loader, self.instance.mc_version
                    ))
                    .small()
                    .color(MUTED()),
                );
            });
            ui.separator();
            // Barre d'actions étroite (WideBar) à droite.
            ui.vertical(|ui| {
                ui.set_min_width(120.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_change_version"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    apply_version = true;
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_install_loader"),
                    !self.loader_busy,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    apply_loader = true;
                }
                ui.separator();
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_open_minecraft"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    open_mc = true;
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_reload"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    reload = true;
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_download_all"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    launch = true;
                }
            });
        });

        if apply_version {
            let version = self.version_draft.trim().to_string();
            if !version.is_empty() {
                self.instance_draft.mc_version = version;
                self.save_instance();
            }
        }
        if apply_loader {
            self.apply_loader_change();
        }
        if open_mc {
            self.open_instance_folder();
        }
        if reload {
            self.refresh_instances();
            self.load_content();
            self.scan_local_mods();
        }
        if launch {
            self.launch();
        }
    }

    // ── Pack géré ─────────────────────────────────────────────────────────
    fn prism_managed_pack_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let Some(pack) = self.instance.managed_pack.clone() else {
            ui.label(tr.t("prism_no_news"));
            return;
        };
        ui.label(RichText::new(tr.t("prism_managed_pack")).strong());
        ui.add_space(6.0);
        egui::Grid::new("managed-pack-grid")
            .num_columns(2)
            .spacing([18.0, 8.0])
            .show(ui, |ui| {
                ui.label("Nom");
                ui.label(pack.name.clone().unwrap_or_else(|| "?".into()));
                ui.end_row();
                ui.label("Identifiant");
                ui.label(pack.id.clone().unwrap_or_else(|| "?".into()));
                ui.end_row();
                ui.label("Version");
                ui.label(
                    pack.version_name
                        .clone()
                        .or(pack.version_id.clone())
                        .unwrap_or_default(),
                );
                ui.end_row();
                ui.label("Source");
                ui.label(pack.kind.clone().unwrap_or_default());
                ui.end_row();
            });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Les mises à jour de packs gérés sont gérées par le launcher.")
                .small()
                .color(MUTED()),
        );
    }

    // ── Mods / Packs de ressources / Packs de shaders ─────────────────────
    fn prism_resource_page(&mut self, ui: &mut egui::Ui, kind: ModsKind) {
        let tr = self.tr;
        let mut toggle: Option<(String, bool)> = None;
        let mut remove: Option<String> = None;
        let mut action: Option<Option<bool>> = None;
        let mut refresh = false;
        let mut open_folder = false;

        let dir = self.instance.game_dir(&self.paths).join(match kind {
            ModsKind::Mod => "mods",
            ModsKind::ResourcePack => "resourcepacks",
            ModsKind::Shader => "shaderpacks",
        });
        let filter = self.resource_filter.trim().to_lowercase();
        let rows: Vec<(String, String, Option<String>, bool)> = match kind {
            ModsKind::Mod => self
                .state
                .mods
                .local
                .mods
                .iter()
                .map(|m| {
                    (
                        m.file_name.clone(),
                        m.name.clone(),
                        m.version.clone(),
                        m.enabled,
                    )
                })
                .collect(),
            ModsKind::ResourcePack => self
                .state
                .mods
                .local
                .resourcepacks
                .iter()
                .map(|p: &LocalPackView| (p.name.clone(), p.name.clone(), None, p.enabled))
                .collect(),
            ModsKind::Shader => self
                .state
                .mods
                .local
                .shaderpacks
                .iter()
                .map(|p: &LocalPackView| (p.name.clone(), p.name.clone(), None, p.enabled))
                .collect(),
        };
        let visible: Vec<_> = rows
            .into_iter()
            .filter(|(file, name, ver, _)| {
                filter.is_empty()
                    || name.to_lowercase().contains(&filter)
                    || file.to_lowercase().contains(&filter)
                    || ver
                        .as_deref()
                        .is_some_and(|v| v.to_lowercase().contains(&filter))
            })
            .collect();
        let installed = visible.len();
        let enabled = visible.iter().filter(|(_, _, _, e)| *e).count();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(
                    tr.t("prism_installed_enabled")
                        .replace("{installed}", &installed.to_string())
                        .replace("{enabled}", &enabled.to_string()),
                )
                .color(MUTED()),
            );
            if self.state.mods.local_busy {
                ui.spinner();
            }
        });
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_min_width((ui.available_width() - 130.0).max(260.0));
                let list_h = (ui.available_height() - 34.0).max(120.0);
                egui::Frame::new()
                    .fill(crate::ui::SURFACE())
                    .inner_margin(egui::Margin::same(1))
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("resource-list", kind as u8))
                            .max_height(list_h)
                            .min_scrolled_height(list_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if visible.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(tr.t("mods_local_empty"))
                                            .small()
                                            .color(MUTED()),
                                    );
                                }
                                for (idx, (file, name, version, is_enabled)) in
                                    visible.iter().enumerate()
                                {
                                    let selected = self
                                        .resource_selected
                                        .as_ref()
                                        .is_some_and(|(k, f)| *k == kind && f == file);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 24.0),
                                        egui::Sense::click(),
                                    );
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let painter = ui.painter();
                                    let fill = if selected {
                                        crate::ui::ACCENT().gamma_multiply(0.35)
                                    } else if resp.hovered() {
                                        crate::ui::SURFACE_HOVER()
                                    } else if idx % 2 == 0 {
                                        ALTERNATE()
                                    } else {
                                        BASE()
                                    };
                                    painter.rect_filled(rect, egui::CornerRadius::same(0), fill);
                                    let box_rect = egui::Rect::from_center_size(
                                        egui::pos2(rect.left() + 16.0, rect.center().y),
                                        egui::vec2(14.0, 14.0),
                                    );
                                    painter.rect_filled(box_rect, egui::CornerRadius::same(2), BASE());
                                    painter.rect_stroke(
                                        box_rect,
                                        egui::CornerRadius::same(2),
                                        egui::Stroke::new(1.0, MUTED()),
                                        egui::StrokeKind::Inside,
                                    );
                                    if *is_enabled {
                                        prism_icons::paint(
                                            painter,
                                            box_rect.shrink(2.0),
                                            Icon::Check,
                                            crate::ui::ACCENT(),
                                        );
                                    }
                                    if resp.clicked() {
                                        // case à cocher à gauche : bascule ; sinon sélection.
                                        if ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
                                            p.x < rect.left() + 30.0
                                        }) {
                                            toggle = Some((file.clone(), !*is_enabled));
                                        } else {
                                            self.resource_selected =
                                                Some((kind, file.clone()));
                                        }
                                    }
                                    painter.text(
                                        egui::pos2(rect.left() + 32.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        name,
                                        egui::FontId::proportional(12.5),
                                        if *is_enabled {
                                            crate::ui::TEXT()
                                        } else {
                                            MUTED()
                                        },
                                    );
                                    if let Some(version) = version {
                                        painter.text(
                                            egui::pos2(rect.left() + 250.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            version,
                                            egui::FontId::proportional(11.0),
                                            MUTED(),
                                        );
                                    }
                                    painter.text(
                                        egui::pos2(rect.right() - 6.0, rect.center().y),
                                        egui::Align2::RIGHT_CENTER,
                                        file,
                                        egui::FontId::proportional(10.5),
                                        MUTED(),
                                    );
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.resource_filter)
                        .hint_text(tr.t("prism_search"))
                        .desired_width(f32::INFINITY),
                );
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_min_width(120.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let has_selected = self
                    .resource_selected
                    .as_ref()
                    .is_some_and(|(k, _)| *k == kind);
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_add_file"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    open_folder = true;
                }
                ui.separator();
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_remove"),
                    has_selected,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    if let Some((_, file)) = self.resource_selected.clone() {
                        remove = Some(file);
                    }
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_enable"),
                    has_selected,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    action = Some(Some(true));
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_disable"),
                    has_selected,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    action = Some(Some(false));
                }
                ui.separator();
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_view_folder"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    open_folder = true;
                }
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_refresh"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    refresh = true;
                }
            });
        });

        if let Some((file, enabled)) = toggle {
            self.local_mod_action(kind, file, Some(enabled));
        }
        if let Some(file) = remove {
            self.local_mod_action(kind, file, None);
            self.resource_selected = None;
        }
        if let Some(state) = action {
            if let Some((_, file)) = self.resource_selected.clone() {
                self.local_mod_action(kind, file, state);
            }
        }
        if open_folder {
            let _ = std::fs::create_dir_all(&dir);
            self.open_folder(dir);
        }
        if refresh {
            self.scan_local_mods();
        }
    }

    // ── Notes (`NotesPage`) ───────────────────────────────────────────────
    fn prism_notes_page(&mut self, ui: &mut egui::Ui) {
        let h = ui.available_height().max(220.0);
        let resp = ui.add_sized(
            [ui.available_width(), h],
            egui::TextEdit::multiline(&mut self.state.instance_notes)
                .desired_width(f32::INFINITY)
                .hint_text("Notes"),
        );
        if resp.changed() {
            self.instance_draft.notes = self.state.instance_notes.clone();
        }
    }

    // ── Autres journaux ───────────────────────────────────────────────────
    fn prism_other_logs_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let logs_dir = self.instance.game_dir(&self.paths).join("logs");
        let mut files: Vec<(String, u64)> = std::fs::read_dir(&logs_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let md = e.metadata().ok()?;
                md.is_file()
                    .then_some((e.file_name().to_string_lossy().to_string(), md.len()))
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut open_folder = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_min_width((ui.available_width() - 130.0).max(240.0));
                ui.horizontal(|ui| {
                    if ui.button(tr.t("prism_refresh")).clicked() {
                        self.selected_log_file = None;
                    }
                    ui.label(RichText::new(format!("{} fichiers", files.len())).small().color(MUTED()));
                });
                egui::ScrollArea::vertical()
                    .id_salt("other-logs-list")
                    .max_height(120.0)
                    .show(ui, |ui| {
                        for (name, size) in &files {
                            let selected = self.selected_log_file.as_deref() == Some(name.as_str());
                            if ui
                                .selectable_label(
                                    selected,
                                    format!("{name}   ({})", crate::state::human_file_size(*size)),
                                )
                                .clicked()
                            {
                                self.selected_log_file = Some(name.clone());
                            }
                        }
                    });
                ui.separator();
                if let Some(name) = &self.selected_log_file {
                    let path = logs_dir.join(name);
                    let content = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| format!("Lecture impossible : {e}"));
                    let h = (ui.available_height() - 10.0).max(80.0);
                    egui::ScrollArea::both()
                        .id_salt("other-log-view")
                        .max_height(h)
                        .show(ui, |ui| {
                            ui.label(RichText::new(content).monospace().size(11.0));
                        });
                } else {
                    ui.label(RichText::new("Sélectionnez un journal.").small().color(MUTED()));
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_min_width(120.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                if prism_icons::side_button(
                    ui,
                    None,
                    tr.t("prism_view_folder"),
                    true,
                    crate::ui::TEXT(),
                )
                .clicked()
                {
                    open_folder = true;
                }
            });
        });
        if open_folder {
            let _ = std::fs::create_dir_all(&logs_dir);
            self.open_folder(logs_dir);
        }
    }
}
