//! Configuration & Diagnostics tab: language, engine options, save/reset LexiConfig, and diagnostics.

use crate::app::{LexiApp, StatusKind};
use crate::i18n::SUPPORTED_LANGS;
use crate::theme::card_frame;
use eframe::egui::{self, Color32, RichText};
use lexishield::config::{get_user_config_path, load_config, reset_config, save_user_config};

/// Persistent UI state for the Config tab.
#[derive(Default)]
pub struct ConfigState {
    pub confirm_reset: bool,
}

/// Renders the Config tab (Tier 2 Adaptive Context Toolbar + settings cards + diagnostics card).
pub fn render(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();

    // Tier 2 Adaptive Context Toolbar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let save_btn = egui::Button::new(
                RichText::new(format!("💾 {}", app.i18n.t("config.btn_save")))
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(palette.accent);
            if ui
                .add(save_btn)
                .on_hover_text(app.i18n.t("config.btn_save_tooltip"))
                .clicked()
            {
                app.config.general.language = app.i18n.lang().to_string();
                app.config.gui.privacy_blur = app.privacy_mode;
                app.config.gui.theme = if app.dark_mode {
                    "dark".to_string()
                } else {
                    "light".to_string()
                };
                match save_user_config(&app.config) {
                    Ok(()) => {
                        app.set_status(StatusKind::Success, app.i18n.t("status.config_saved"))
                    }
                    Err(err) => app.set_status(
                        StatusKind::Error,
                        format!("{} {err}", app.i18n.t("status.config_save_error")),
                    ),
                }
            }

            if ui
                .button(format!("↺ {}", app.i18n.t("config.btn_reset")))
                .on_hover_text(app.i18n.t("config.btn_reset_tooltip"))
                .clicked()
            {
                app.config_tab.confirm_reset = true;
            }

            if ui.button("🔄 Reload").clicked() {
                app.config = load_config(None);
                app.i18n.set_language(&app.config.general.language);
                app.privacy_mode = app.config.gui.privacy_blur;
                app.set_status(StatusKind::Info, app.i18n.t("config.tip_title"));
            }
        });
    });

    if app.config_tab.confirm_reset {
        ui.add_space(6.0);
        card_frame(palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(app.i18n.t("status.config_reset_confirm"))
                        .color(palette.warning)
                        .strong(),
                );
                if ui
                    .button(RichText::new(app.i18n.t("common.confirm")).color(palette.danger))
                    .clicked()
                {
                    app.config_tab.confirm_reset = false;
                    match reset_config() {
                        Ok(_) => {
                            app.config = load_config(None);
                            app.i18n.set_language(&app.config.general.language);
                            app.privacy_mode = app.config.gui.privacy_blur;
                            app.set_status(
                                StatusKind::Success,
                                app.i18n.t("status.config_reset_ok"),
                            );
                        }
                        Err(err) => app.set_status(
                            StatusKind::Error,
                            format!("{} {err}", app.i18n.t("status.config_save_error")),
                        ),
                    }
                }
                if ui.button(app.i18n.t("common.cancel")).clicked() {
                    app.config_tab.confirm_reset = false;
                }
            });
        });
    }

    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .id_salt("config_scroll_area")
        .show(ui, |ui| {
            // Card 1: Appearance, Language & Security
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new(app.i18n.t("config.block4_title"))
                        .strong()
                        .color(palette.accent),
                );
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label(format!("{}:", app.i18n.t("config.language")));
                    let current_lang = app.i18n.lang().to_string();
                    let current_label = SUPPORTED_LANGS
                        .iter()
                        .find(|(code, _)| *code == current_lang)
                        .map_or("English", |(_, name)| *name);

                    let mut selected_lang = current_lang.clone();
                    egui::ComboBox::from_id_salt("config_lang_combo")
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for (code, label) in SUPPORTED_LANGS {
                                ui.selectable_value(
                                    &mut selected_lang,
                                    (*code).to_string(),
                                    format!("{label} ({code})"),
                                );
                            }
                        });
                    if selected_lang != current_lang {
                        app.i18n.set_language(&selected_lang);
                        app.config.general.language = selected_lang;
                    }
                });

                ui.checkbox(&mut app.privacy_mode, app.i18n.t("config.privacy_blur"));
            });

            ui.add_space(8.0);

            // Card 2: Protection Engine
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new(app.i18n.t("config.block1_title"))
                        .strong()
                        .color(palette.accent),
                );
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label("Min token length:");
                    ui.add(
                        egui::DragValue::new(&mut app.config.general.min_token_length)
                            .range(2..=32),
                    );
                });

                ui.checkbox(
                    &mut app.config.general.strict_word_boundaries,
                    "Strict word boundaries (\\b)",
                );
                ui.checkbox(
                    &mut app.config.general.preserve_json_keys,
                    "Preserve JSON object keys",
                );
                ui.checkbox(
                    &mut app.config.general.preserve_xml_tags,
                    "Preserve XML tag & attribute names",
                );
                ui.checkbox(
                    &mut app.config.general.preserve_log_headers,
                    "Preserve structured log headers & field names",
                );
                ui.checkbox(
                    &mut app.config.general.validate_syntax_post_process,
                    "Post-process syntax validation",
                );
                ui.checkbox(
                    &mut app.config.ignore.ignore_netmasks,
                    app.i18n.t("config.exclude_netmasks"),
                );
            });

            ui.add_space(8.0);

            // Card 3: Diagnostics & Telemetry (strictly inside Settings, never on Tier 1/2 toolbars)
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new(app.i18n.t("help.logs_h4"))
                        .strong()
                        .color(palette.accent),
                );
                ui.separator();

                let cfg_path = get_user_config_path().map_or_else(
                    |e| format!("Unavailable ({e})"),
                    |p| p.display().to_string(),
                );
                let vault_path = app
                    .active_vault_path
                    .as_ref()
                    .map_or_else(|| "(none)".to_string(), |p| p.display().to_string());

                egui::Grid::new("diagnostics_grid")
                    .num_columns(2)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("LexiShield egui:").color(palette.text_muted));
                        ui.label(RichText::new(env!("CARGO_PKG_VERSION")).monospace());
                        ui.end_row();

                        ui.label(RichText::new("config.toml:").color(palette.text_muted));
                        ui.label(RichText::new(cfg_path).monospace());
                        ui.end_row();

                        ui.label(RichText::new("Active vault:").color(palette.text_muted));
                        ui.label(RichText::new(vault_path).monospace());
                        ui.end_row();

                        ui.label(RichText::new("Loaded mappings:").color(palette.text_muted));
                        ui.label(RichText::new(app.mappings.len().to_string()).monospace());
                        ui.end_row();

                        ui.label(RichText::new("Custom rules:").color(palette.text_muted));
                        ui.label(
                            RichText::new(app.config.custom_rules.len().to_string()).monospace(),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Ignored domains:").color(palette.text_muted));
                        ui.label(
                            RichText::new(app.config.ignore.ignored_domains.len().to_string())
                                .monospace(),
                        );
                        ui.end_row();
                    });
            });
        });
}
