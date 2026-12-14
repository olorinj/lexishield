//! Vaults management tab: list, create, select/unlock, set/change password, delete, and restore .bak.

use crate::app::{LexiApp, ModalState};
use crate::theme::card_frame;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;

/// Persistent UI state for the Vaults tab.
#[derive(Default)]
pub struct VaultsState;

/// Renders the Vaults tab (Tier 2 Adaptive Context Toolbar + virtualized vault table).
pub fn render(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();

    // Tier 2 Adaptive Context Toolbar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let new_btn = egui::Button::new(
                RichText::new(format!("➕ {}", app.i18n.t("vaults.btn_new")))
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(palette.accent);
            if ui.add(new_btn).clicked() {
                app.modal = ModalState::CreateVault {
                    name: String::new(),
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                };
            }

            if ui.button("🔄 Refresh").clicked() {
                app.refresh_vaults();
            }

            ui.separator();

            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    app.i18n.t("vaults.active_vault"),
                    app.active_vault_name
                ))
                .strong(),
            );

            if app.active_vault_encrypted && !app.active_vault_unlocked {
                if ui
                    .button(format!("🔓 {}", app.i18n.t("vaults.btn_unlock")))
                    .clicked()
                    && let Some(path) = app.active_vault_path.clone()
                {
                    app.modal = ModalState::UnlockVault {
                        vault_name: app.active_vault_name.clone(),
                        vault_path: path,
                        password: String::new(),
                        error: None,
                    };
                }
            } else if app.active_vault_encrypted && app.active_vault_unlocked {
                if ui
                    .button(format!("🔒 {}", app.i18n.t("vaults.btn_lock")))
                    .clicked()
                {
                    app.active_vault_password = None;
                    app.active_vault_unlocked = false;
                    app.mappings.clear();
                    app.set_status(
                        crate::app::StatusKind::Info,
                        format!(
                            "🔒 {} ({})",
                            app.active_vault_name,
                            app.i18n.t("header.vault_locked")
                        ),
                    );
                }
            }
        });
    });

    ui.add_space(8.0);

    if app.vaults.is_empty() {
        card_frame(palette).show(ui, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(app.i18n.t("vaults.empty")).color(palette.text_muted));
            });
        });
        return;
    }

    // Defer actions triggered inside the table closure so we don't double-borrow `app`.
    let mut action_select: Option<lexishield::VaultFileInfo> = None;
    let mut action_password: Option<(String, bool)> = None;
    let mut action_restore_bak: Option<String> = None;
    let mut action_delete: Option<String> = None;

    let vaults_snapshot = app.vaults.clone();

    card_frame(palette).show(ui, |ui| {
        let available_height = ui.available_height().max(180.0);
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(available_height)
            .max_scroll_height(available_height)
            .column(Column::initial(200.0).at_least(150.0))
            .column(Column::exact(120.0))
            .column(Column::exact(85.0))
            .column(Column::remainder().at_least(140.0))
            .column(Column::exact(280.0))
            .header(26.0, |mut header| {
                header.col(|ui| {
                    ui.strong(app.i18n.t("vaults.col_filename"));
                });
                header.col(|ui| {
                    ui.strong(app.i18n.t("vaults.col_status"));
                });
                header.col(|ui| {
                    ui.strong(app.i18n.t("vaults.col_size"));
                });
                header.col(|ui| {
                    ui.strong(app.i18n.t("vaults.col_path"));
                });
                header.col(|ui| {
                    ui.strong(app.i18n.t("vaults.col_actions"));
                });
            })
            .body(|body| {
                body.rows(30.0, vaults_snapshot.len(), |mut row| {
                    let info = &vaults_snapshot[row.index()];
                    let is_active = info.name == app.active_vault_name;

                    row.col(|ui| {
                        let label = if is_active {
                            RichText::new(format!("★ {}", info.name))
                                .strong()
                                .color(palette.accent)
                        } else {
                            RichText::new(&info.name)
                        };
                        ui.label(label);
                    });

                    row.col(|ui| {
                        if info.is_encrypted {
                            let status_txt = if is_active && app.active_vault_unlocked {
                                format!("🔓 {}", app.i18n.t("header.vault_unlocked"))
                            } else {
                                format!("🔒 {}", app.i18n.t("vaults.status_encrypted"))
                            };
                            ui.label(RichText::new(status_txt).color(palette.success));
                        } else {
                            ui.label(
                                RichText::new(format!("📄 {}", app.i18n.t("vaults.status_plain")))
                                    .color(palette.warning),
                            );
                        }
                    });

                    row.col(|ui| {
                        ui.label(
                            RichText::new(&info.size_formatted)
                                .monospace()
                                .color(palette.text_muted),
                        );
                    });

                    row.col(|ui| {
                        ui.label(RichText::new(&info.path).small().color(palette.text_muted));
                    });

                    row.col(|ui| {
                        let act_label =
                            if is_active && info.is_encrypted && !app.active_vault_unlocked {
                                format!("🔓 {}", app.i18n.t("vaults.btn_unlock"))
                            } else {
                                app.i18n.t("vaults.btn_activate")
                            };
                        if ui
                            .small_button(act_label)
                            .on_hover_text(app.i18n.t("vaults.activate_tooltip"))
                            .clicked()
                        {
                            action_select = Some(info.clone());
                        }

                        let pwd_tip = if info.is_encrypted {
                            app.i18n.t("vaults.change_password_tooltip")
                        } else {
                            app.i18n.t("vaults.set_password_tooltip")
                        };
                        if ui.small_button("🔑").on_hover_text(pwd_tip).clicked() {
                            action_password = Some((info.name.clone(), info.is_encrypted));
                        }

                        if info.has_backup
                            && ui
                                .small_button("⏪ .bak")
                                .on_hover_text(app.i18n.t("vaults.restore_bak_tooltip"))
                                .clicked()
                        {
                            action_restore_bak = Some(info.name.clone());
                        }

                        if ui
                            .small_button(RichText::new("🗑").color(palette.danger))
                            .on_hover_text(app.i18n.t("vaults.delete_tooltip"))
                            .clicked()
                        {
                            action_delete = Some(info.name.clone());
                        }
                    });
                });
            });
    });

    if let Some(info) = action_select {
        if info.is_encrypted {
            app.modal = ModalState::UnlockVault {
                vault_name: info.name,
                vault_path: PathBuf::from(info.path),
                password: String::new(),
                error: None,
            };
        } else {
            app.select_vault(&info);
        }
    }

    if let Some((vault_name, is_encrypted)) = action_password {
        app.modal = ModalState::ChangeVaultPassword {
            vault_name,
            is_encrypted,
            current_password: String::new(),
            new_password: String::new(),
            confirm_password: String::new(),
            error: None,
        };
    }

    if let Some(vault_name) = action_restore_bak {
        app.modal = ModalState::ConfirmRestoreBackup { vault_name };
    }

    if let Some(vault_name) = action_delete {
        app.modal = ModalState::ConfirmDeleteVault { vault_name };
    }
}
