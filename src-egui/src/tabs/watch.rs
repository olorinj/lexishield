//! Background clipboard watcher tab with direction toggle and bounded FIFO history (max 500).

use crate::app::{LexiApp, StatusKind};
use crate::theme::card_frame;
use eframe::egui::{self, Color32, RichText};
use lexishield::{
    FormatType, Mapping, ObfuscatorEngine,
    clipboard::{clear_clipboard, get_clipboard_text, set_clipboard_text},
    save_mappings_auto,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

const MAX_WATCH_HISTORY: usize = 500;
const POLL_INTERVAL_MS: u64 = 300;

/// Direction of automatic clipboard transformation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchDirection {
    Protect,
    Restore,
}

/// Single intercepted clipboard event stored in the bounded FIFO history.
#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub seq: usize,
    pub direction: WatchDirection,
    pub replacements: usize,
    pub captured_preview: String,
    pub result_preview: String,
    pub updated_mappings: Option<Vec<Mapping>>,
}

/// Persistent UI state for the Watch tab.
pub struct WatchState {
    pub direction: WatchDirection,
    pub format: FormatType,
    pub running: bool,
    pub stop_flag: Option<Arc<AtomicBool>>,
    pub event_rx: Option<Receiver<WatchEvent>>,
    pub history: VecDeque<WatchEvent>,
    pub event_counter: usize,
}

impl Default for WatchState {
    fn default() -> Self {
        Self {
            direction: WatchDirection::Protect,
            format: FormatType::Auto,
            running: false,
            stop_flag: None,
            event_rx: None,
            history: VecDeque::with_capacity(64),
            event_counter: 0,
        }
    }
}

impl WatchState {
    /// Signals the background clipboard thread to stop cleanly.
    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(false, Ordering::SeqCst);
        }
        self.event_rx = None;
        self.running = false;
    }
}

impl Drop for WatchState {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Polls incoming clipboard watcher events and pushes them into the bounded FIFO queue.
pub fn poll_worker(app: &mut LexiApp, ctx: &egui::Context) {
    if !app.watch.running {
        return;
    }

    let mut received = Vec::new();
    let mut disconnected = false;

    if let Some(rx) = &app.watch.event_rx {
        loop {
            match rx.try_recv() {
                Ok(ev) => received.push(ev),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
    }

    for mut ev in received {
        app.watch.event_counter += 1;
        ev.seq = app.watch.event_counter;
        if let Some(new_maps) = ev.updated_mappings.take() {
            app.mappings = new_maps;
        }
        if app.watch.history.len() >= MAX_WATCH_HISTORY {
            app.watch.history.pop_back();
        }
        app.watch.history.push_front(ev);
    }

    if disconnected {
        app.watch.stop();
        app.set_status(StatusKind::Info, app.i18n.t("status.watch_stopped"));
    } else {
        ctx.request_repaint_after(Duration::from_millis(POLL_INTERVAL_MS));
    }
}

/// Renders the Watch tab (Tier 2 Adaptive Context Toolbar + live status + bounded FIFO history).
pub fn render(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();

    // Tier 2 Adaptive Context Toolbar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if app.watch.running {
                let stop_btn = egui::Button::new(
                    RichText::new(format!("⏸ {}", app.i18n.t("watch.btn_stop")))
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(palette.danger);
                if ui.add(stop_btn).clicked() {
                    app.watch.stop();
                    app.set_status(StatusKind::Info, app.i18n.t("status.watch_stopped"));
                }
            } else {
                let start_btn = egui::Button::new(
                    RichText::new(format!("👀 {}", app.i18n.t("watch.btn_start")))
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(palette.accent);
                if ui.add(start_btn).clicked() {
                    start_watcher(app);
                }
            }

            ui.separator();

            // Direction toggle (disabled while running so worker stays deterministic)
            ui.add_enabled_ui(!app.watch.running, |ui| {
                ui.selectable_value(
                    &mut app.watch.direction,
                    WatchDirection::Protect,
                    format!("🛡 {}", app.i18n.t("watch.flow_orig_to_prot")),
                );
                ui.selectable_value(
                    &mut app.watch.direction,
                    WatchDirection::Restore,
                    format!("🔄 {}", app.i18n.t("watch.flow_prot_to_orig")),
                );
            });

            ui.separator();

            if ui
                .button(format!("🧹 {}", app.i18n.t("watch.btn_clear_clip")))
                .clicked()
            {
                match clear_clipboard() {
                    Ok(()) => app.set_status(
                        StatusKind::Success,
                        app.i18n.t("status.clipboard_cleared_ok"),
                    ),
                    Err(err) => app.set_status(
                        StatusKind::Error,
                        format!("{} {err}", app.i18n.t("status.clipboard_clear_error")),
                    ),
                }
            }

            if ui
                .button(format!("🗑 {}", app.i18n.t("watch.clear_history")))
                .clicked()
            {
                app.watch.history.clear();
            }
        });
    });

    ui.add_space(8.0);

    // Status summary card
    card_frame(palette).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (dot_color, status_text) = if app.watch.running {
                (palette.success, app.i18n.t("watch.status_active"))
            } else {
                (palette.text_muted, app.i18n.t("watch.status_inactive"))
            };
            ui.label(RichText::new("●").color(dot_color));
            ui.label(RichText::new(status_text).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} / {MAX_WATCH_HISTORY} {}",
                        app.watch.history.len(),
                        app.i18n.t("watch.events_unit")
                    ))
                    .small()
                    .color(palette.text_muted),
                );
            });
        });
    });

    ui.add_space(8.0);

    // Bounded FIFO event history
    if app.watch.history.is_empty() {
        card_frame(palette).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.label(
                    RichText::new(app.i18n.t("watch.waiting_activity"))
                        .strong()
                        .color(palette.text_muted),
                );
                ui.label(
                    RichText::new(app.i18n.t("watch.waiting_hint"))
                        .small()
                        .color(palette.text_muted),
                );
                ui.add_space(24.0);
            });
        });
        return;
    }

    let available_height = ui.available_height().max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("watch_history_scroll")
        .max_height(available_height)
        .show(ui, |ui| {
            for ev in &app.watch.history {
                card_frame(palette).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (badge_txt, badge_color) = match ev.direction {
                            WatchDirection::Protect => {
                                (app.i18n.t("watch.badge_protection"), palette.accent)
                            }
                            WatchDirection::Restore => {
                                (app.i18n.t("watch.badge_restoration"), palette.success)
                            }
                        };
                        ui.label(
                            RichText::new(format!("#{} · {badge_txt}", ev.seq))
                                .strong()
                                .color(badge_color),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                ev.replacements,
                                app.i18n.t("watch.entities_recognized")
                            ))
                            .small()
                            .color(palette.text_muted),
                        );
                    });

                    ui.separator();

                    let captured = app.mask_sensitive(&ev.captured_preview);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(app.i18n.t("watch.captured_text"))
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.label(RichText::new(captured.as_ref()).monospace().small());
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(app.i18n.t("watch.clipboard_result"))
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(&ev.result_preview)
                                .monospace()
                                .small()
                                .color(palette.success),
                        );
                    });
                });
                ui.add_space(6.0);
            }
        });
}

fn start_watcher(app: &mut LexiApp) {
    app.watch.stop();

    let direction = app.watch.direction;
    let format = app.watch.format;
    let config = app.config.clone();
    let existing_mappings = app.mappings.clone();
    let vault_save_target: Option<(PathBuf, Option<String>)> = if app.active_vault_unlocked {
        app.active_vault_path
            .clone()
            .map(|p| (p, app.active_vault_password.clone()))
    } else {
        None
    };

    let running = Arc::new(AtomicBool::new(true));
    let worker_running = Arc::clone(&running);
    let (tx, rx) = mpsc::channel();

    app.watch.stop_flag = Some(running);
    app.watch.event_rx = Some(rx);
    app.watch.running = true;

    let msg_key = match direction {
        WatchDirection::Protect => "status.watch_started_protect",
        WatchDirection::Restore => "status.watch_started_restore",
    };
    app.set_status(StatusKind::Success, app.i18n.t(msg_key));

    thread::spawn(move || {
        let mut engine = ObfuscatorEngine::new(config);
        if let Err(err) = engine.manager.load_mappings(existing_mappings) {
            log::error!("Watch worker failed to load initial mappings: {err}");
            return;
        }

        let mut last_seen = get_clipboard_text().unwrap_or_default();

        while worker_running.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));

            let current_text = match get_clipboard_text() {
                Ok(text) => text,
                Err(err) => {
                    log::warn!("Clipboard read warning in watch worker: {err}");
                    continue;
                }
            };

            if current_text.trim().is_empty() || current_text == last_seen {
                continue;
            }

            match direction {
                WatchDirection::Protect => {
                    if let Err(err) = engine.scan_and_register_mappings(&current_text) {
                        log::warn!("Watch scan warning: {err}");
                        last_seen = current_text;
                        continue;
                    }
                    match engine.obfuscate_text(&current_text, format) {
                        Ok((obfuscated, report)) => {
                            if obfuscated == current_text {
                                last_seen = current_text;
                                continue;
                            }
                            if let Err(err) = set_clipboard_text(&obfuscated) {
                                log::warn!("Clipboard write warning in watch worker: {err}");
                            }
                            last_seen.clone_from(&obfuscated);

                            let all_maps = engine.manager.get_mappings();
                            if let Some((path, pwd)) = &vault_save_target
                                && let Err(err) =
                                    save_mappings_auto(path, &all_maps, pwd.as_deref())
                            {
                                log::warn!("Watch worker failed to save vault: {err}");
                            }

                            let _ = tx.send(WatchEvent {
                                seq: 0,
                                direction,
                                replacements: report.replacements_applied,
                                captured_preview: truncate_preview(&current_text, 160),
                                result_preview: truncate_preview(&obfuscated, 160),
                                updated_mappings: Some(all_maps),
                            });
                        }
                        Err(err) => {
                            log::warn!("Watch protect error: {err}");
                            last_seen = current_text;
                        }
                    }
                }
                WatchDirection::Restore => match engine.deobfuscate_text(&current_text, format) {
                    Ok((restored, report)) => {
                        if restored == current_text {
                            last_seen = current_text;
                            continue;
                        }
                        if let Err(err) = set_clipboard_text(&restored) {
                            log::warn!("Clipboard write warning in watch worker: {err}");
                        }
                        last_seen.clone_from(&restored);

                        let _ = tx.send(WatchEvent {
                            seq: 0,
                            direction,
                            replacements: report.replacements_applied,
                            captured_preview: truncate_preview(&current_text, 160),
                            result_preview: truncate_preview(&restored, 160),
                            updated_mappings: None,
                        });
                    }
                    Err(err) => {
                        log::warn!("Watch restore error: {err}");
                        last_seen = current_text;
                    }
                },
            }
        }
    });
}

fn truncate_preview(input: &str, max_chars: usize) -> String {
    let single_line = input.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}
