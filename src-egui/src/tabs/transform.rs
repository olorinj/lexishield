//! Bidirectional Transform tab (Clear Text <-> Protected Text) with background worker threads.

use crate::app::{LexiApp, StatusKind};
use crate::theme::card_frame;
use eframe::egui::{self, Color32, RichText};
use lexishield::{FormatType, Mapping, ObfuscationReport, ObfuscatorEngine, save_mappings_auto};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

/// Direction of an asynchronous transformation job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformDirection {
    Protect,
    Restore,
}

/// Result returned from a background transformation worker thread.
pub struct TransformWorkerResult {
    pub direction: TransformDirection,
    pub output: Result<(String, ObfuscationReport, Vec<Mapping>), String>,
    pub vault_save_warning: Option<String>,
}

/// Persistent UI state for the Transform tab.
pub struct TransformState {
    pub clear_text: String,
    pub protected_text: String,
    pub format: FormatType,
    pub peek_clear: bool,
    pub worker_rx: Option<Receiver<TransformWorkerResult>>,
    pub worker_direction: Option<TransformDirection>,
}

impl Default for TransformState {
    fn default() -> Self {
        Self {
            clear_text: String::new(),
            protected_text: String::new(),
            format: FormatType::Auto,
            peek_clear: false,
            worker_rx: None,
            worker_direction: None,
        }
    }
}

impl TransformState {
    /// Returns whether a background transformation thread is currently running.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.worker_rx.is_some()
    }
}

/// Polls the active background transform worker (non-blocking) and applies completed results.
pub fn poll_worker(app: &mut LexiApp, ctx: &egui::Context) {
    let finished = if let Some(rx) = &app.transform.worker_rx {
        match rx.try_recv() {
            Ok(result) => Some(Ok(result)),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint();
                None
            }
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
        }
    } else {
        None
    };

    if let Some(outcome) = finished {
        app.transform.worker_rx = None;
        app.transform.worker_direction = None;

        match outcome {
            Ok(res) => match res.output {
                Ok((text, report, updated_mappings)) => {
                    app.last_elapsed_ms = Some(report.elapsed_ms);
                    app.last_replacements = Some(report.replacements_applied);
                    app.last_format = Some(report.format_detected);

                    match res.direction {
                        TransformDirection::Protect => {
                            app.transform.protected_text = text;
                            app.mappings = updated_mappings;
                            let mut msg = format!(
                                "{} {} {} ({:.1} ms)",
                                app.i18n.t("status.data_protected_ok"),
                                report.replacements_applied,
                                app.i18n.t("status.tokens_protected_unit"),
                                report.elapsed_ms
                            );
                            if let Some(warn) = res.vault_save_warning {
                                msg.push_str(&format!(" — {warn}"));
                                app.set_status(StatusKind::Warning, msg);
                            } else {
                                app.set_status(StatusKind::Success, msg);
                            }
                        }
                        TransformDirection::Restore => {
                            app.transform.clear_text = text;
                            let msg = format!(
                                "{} {} {} ({:.1} ms)",
                                app.i18n.t("status.data_restored_ok"),
                                report.replacements_applied,
                                app.i18n.t("status.tokens_restored_unit"),
                                report.elapsed_ms
                            );
                            app.set_status(StatusKind::Success, msg);
                        }
                    }
                }
                Err(err) => {
                    let prefix = match res.direction {
                        TransformDirection::Protect => app.i18n.t("status.protect_error"),
                        TransformDirection::Restore => app.i18n.t("status.restore_error"),
                    };
                    app.set_status(StatusKind::Error, format!("{prefix} {err}"));
                }
            },
            Err(()) => {
                app.set_status(
                    StatusKind::Error,
                    format!(
                        "{}: worker channel disconnected",
                        app.i18n.t("common.error")
                    ),
                );
            }
        }
    }
}

/// Renders the Transform tab (Tier 2 Adaptive Context Toolbar + split editors).
pub fn render(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let busy = app.transform.is_busy();

    // Tier 2 Adaptive Context Toolbar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{}:", app.i18n.t("footer.detected_format_tooltip")))
                    .color(palette.text_muted),
            );
            egui::ComboBox::from_id_salt("transform_format_combo")
                .selected_text(format_label(app.transform.format, &app.i18n))
                .show_ui(ui, |ui| {
                    for fmt in [
                        FormatType::Auto,
                        FormatType::Json,
                        FormatType::Xml,
                        FormatType::Log,
                        FormatType::Plaintext,
                        FormatType::Idoc,
                    ] {
                        ui.selectable_value(
                            &mut app.transform.format,
                            fmt,
                            format_label(fmt, &app.i18n),
                        );
                    }
                });

            ui.separator();

            let protect_label = format!("🛡 ➔ {}", app.i18n.t("studio.btn_anonymize"));
            let protect_btn =
                egui::Button::new(RichText::new(protect_label).strong().color(Color32::WHITE))
                    .fill(palette.accent);
            if ui
                .add_enabled(!busy, protect_btn)
                .on_hover_text(app.i18n.t("studio.btn_protect_title"))
                .clicked()
            {
                spawn_transform(app, TransformDirection::Protect);
            }

            let restore_label = format!("⮜ 🔄 {}", app.i18n.t("studio.btn_deanonymize"));
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(RichText::new(restore_label).strong()),
                )
                .on_hover_text(app.i18n.t("studio.btn_restore_title"))
                .clicked()
            {
                spawn_transform(app, TransformDirection::Restore);
            }

            if busy {
                ui.spinner();
                ui.label(RichText::new(app.i18n.t("common.loading")).color(palette.accent));
            }

            ui.separator();

            if ui
                .button(format!("📋 {}", app.i18n.t("studio.btn_copy")))
                .on_hover_text(app.i18n.t("studio.copy_protected_tooltip"))
                .clicked()
            {
                copy_to_clipboard(app, &app.transform.protected_text.clone());
            }

            if ui
                .button(format!("🧹 {}", app.i18n.t("studio.clear_all")))
                .on_hover_text(app.i18n.t("studio.clear_all_tooltip"))
                .clicked()
            {
                app.transform.clear_text.clear();
                app.transform.protected_text.clear();
                app.set_status(StatusKind::Info, app.i18n.t("status.panels_cleared"));
            }
        });
    });

    ui.add_space(8.0);

    // Symmetric split editors
    let available_height = (ui.available_height() - 8.0).max(200.0);
    ui.columns(2, |columns| {
        // Left column: Clear Text
        card_frame(palette).show(&mut columns[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(app.i18n.t("studio.panel_clear"))
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let chars = app.transform.clear_text.chars().count();
                    let lines = app.transform.clear_text.lines().count();
                    ui.label(
                        RichText::new(format!(
                            "{chars} {} · {lines} {}",
                            app.i18n.t("studio.unit_chars"),
                            app.i18n.t("studio.unit_lines")
                        ))
                        .small()
                        .color(palette.text_muted),
                    );
                    if app.privacy_mode {
                        let peek_resp = ui
                            .button("👁")
                            .on_hover_text(app.i18n.t("studio.privacy_tooltip_active"));
                        app.transform.peek_clear =
                            peek_resp.is_pointer_button_down_on() || peek_resp.hovered();
                    } else {
                        app.transform.peek_clear = false;
                    }
                    if ui
                        .small_button(app.i18n.t("studio.btn_copy"))
                        .on_hover_text(app.i18n.t("studio.copy_clear_tooltip"))
                        .clicked()
                    {
                        let text = app.transform.clear_text.clone();
                        copy_to_clipboard(app, &text);
                    }
                });
            });

            ui.separator();

            let editor_height = (available_height - 54.0).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt("transform_clear_scroll")
                .max_height(editor_height)
                .show(ui, |ui| {
                    if app.privacy_mode && !app.transform.peek_clear {
                        let mut masked = if app.transform.clear_text.is_empty() {
                            String::new()
                        } else {
                            mask_multiline(&app.transform.clear_text)
                        };
                        ui.add_sized(
                            [ui.available_width(), editor_height],
                            egui::TextEdit::multiline(&mut masked)
                                .code_editor()
                                .interactive(false)
                                .hint_text(app.i18n.t("studio.input_placeholder")),
                        );
                    } else {
                        ui.add_sized(
                            [ui.available_width(), editor_height],
                            egui::TextEdit::multiline(&mut app.transform.clear_text)
                                .code_editor()
                                .hint_text(app.i18n.t("studio.input_placeholder")),
                        );
                    }
                });
        });

        // Right column: Protected Text
        card_frame(palette).show(&mut columns[1], |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(app.i18n.t("studio.panel_protected"))
                        .strong()
                        .color(palette.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let chars = app.transform.protected_text.chars().count();
                    let lines = app.transform.protected_text.lines().count();
                    ui.label(
                        RichText::new(format!(
                            "{chars} {} · {lines} {}",
                            app.i18n.t("studio.unit_chars"),
                            app.i18n.t("studio.unit_lines")
                        ))
                        .small()
                        .color(palette.text_muted),
                    );
                    if ui
                        .small_button(app.i18n.t("studio.btn_copy"))
                        .on_hover_text(app.i18n.t("studio.copy_protected_tooltip"))
                        .clicked()
                    {
                        let text = app.transform.protected_text.clone();
                        copy_to_clipboard(app, &text);
                    }
                });
            });

            ui.separator();

            let editor_height = (available_height - 54.0).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt("transform_protected_scroll")
                .max_height(editor_height)
                .show(ui, |ui| {
                    ui.add_sized(
                        [ui.available_width(), editor_height],
                        egui::TextEdit::multiline(&mut app.transform.protected_text)
                            .code_editor()
                            .hint_text(app.i18n.t("studio.output_placeholder")),
                    );
                });
        });
    });
}

fn spawn_transform(app: &mut LexiApp, direction: TransformDirection) {
    let source = match direction {
        TransformDirection::Protect => app.transform.clear_text.clone(),
        TransformDirection::Restore => app.transform.protected_text.clone(),
    };

    if source.trim().is_empty() {
        let prompt_key = match direction {
            TransformDirection::Protect => "status.enter_clear_text_prompt",
            TransformDirection::Restore => "status.enter_prot_text_prompt",
        };
        app.set_status(StatusKind::Warning, app.i18n.t(prompt_key));
        return;
    }

    let config = app.config.clone();
    let existing_mappings = app.mappings.clone();
    let format = app.transform.format;
    let vault_save_target: Option<(PathBuf, Option<String>)> = if app.active_vault_unlocked {
        app.active_vault_path
            .clone()
            .map(|path| (path, app.active_vault_password.clone()))
    } else {
        None
    };

    let (tx, rx) = mpsc::channel();
    app.transform.worker_rx = Some(rx);
    app.transform.worker_direction = Some(direction);

    thread::spawn(move || {
        let mut engine = ObfuscatorEngine::new(config);
        if let Err(err) = engine.manager.load_mappings(existing_mappings) {
            let _ = tx.send(TransformWorkerResult {
                direction,
                output: Err(err.to_string()),
                vault_save_warning: None,
            });
            return;
        }

        let mut vault_save_warning = None;
        let output = match direction {
            TransformDirection::Protect => {
                if let Err(err) = engine.scan_and_register_mappings(&source) {
                    Err(err.to_string())
                } else {
                    match engine.obfuscate_text(&source, format) {
                        Ok((result_text, report)) => {
                            let all_mappings = engine.manager.get_mappings();
                            if let Some((path, pwd)) = vault_save_target
                                && let Err(err) =
                                    save_mappings_auto(&path, &all_mappings, pwd.as_deref())
                            {
                                log::warn!("Failed to persist updated vault mappings: {err}");
                                vault_save_warning = Some(format!("Vault save warning: {err}"));
                            }
                            Ok((result_text, report, all_mappings))
                        }
                        Err(err) => Err(err.to_string()),
                    }
                }
            }
            TransformDirection::Restore => match engine.deobfuscate_text(&source, format) {
                Ok((result_text, report)) => {
                    let all_mappings = engine.manager.get_mappings();
                    Ok((result_text, report, all_mappings))
                }
                Err(err) => Err(err.to_string()),
            },
        };

        let _ = tx.send(TransformWorkerResult {
            direction,
            output,
            vault_save_warning,
        });
    });
}

fn copy_to_clipboard(app: &mut LexiApp, text: &str) {
    match lexishield::clipboard::set_clipboard_text(text) {
        Ok(()) => app.set_status(StatusKind::Success, app.i18n.t("status.copied")),
        Err(err) => app.set_status(
            StatusKind::Error,
            format!("{} {err}", app.i18n.t("status.copy_error")),
        ),
    }
}

fn mask_multiline(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                "••••••••".to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_label(format: FormatType, i18n: &crate::i18n::I18n) -> String {
    match format {
        FormatType::Auto => i18n.t("studio.format_auto"),
        FormatType::Json => "JSON".to_string(),
        FormatType::Xml => "XML".to_string(),
        FormatType::Log => "LOG".to_string(),
        FormatType::Plaintext => i18n.t("studio.format_plain"),
        FormatType::Idoc => "SAP IDoc".to_string(),
    }
}
