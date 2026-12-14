//! Virtualized Token Pairs management tab with filtering, sorting, uniqueness checks, and batch actions.

use crate::app::{LexiApp, StatusKind};
use crate::theme::card_frame;
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use lexishield::{DetectorType, Mapping};
use std::collections::HashSet;

/// Visibility filter for the Pairs table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairFilter {
    All,
    Protected,
    Ignored,
}

/// Sortable columns in the Pairs table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Type,
    Original,
    Protected,
}

/// Persistent UI state for the Pairs tab.
pub struct PairsState {
    pub filter: PairFilter,
    pub search: String,
    pub sort_col: SortColumn,
    pub sort_asc: bool,
    pub selected_originals: HashSet<String>,
    pub show_add_form: bool,
    pub new_original: String,
    pub new_protected: String,
    pub new_detector: DetectorType,
}

impl Default for PairsState {
    fn default() -> Self {
        Self {
            filter: PairFilter::All,
            search: String::new(),
            sort_col: SortColumn::Original,
            sort_asc: true,
            selected_originals: HashSet::new(),
            show_add_form: false,
            new_original: String::new(),
            new_protected: String::new(),
            new_detector: DetectorType::Custom("Manual".to_string()),
        }
    }
}

/// Renders the Pairs tab (Tier 2 Adaptive Context Toolbar + Add form + virtualized TableBuilder).
pub fn render(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();

    // Compute filtered & sorted indices into app.mappings
    let query = app.pairs.search.trim().to_ascii_lowercase();
    let mut visible_indices: Vec<usize> = app
        .mappings
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            let is_ignored = m.omitted || m.pseudonym == "=";
            let pass_filter = match app.pairs.filter {
                PairFilter::All => true,
                PairFilter::Protected => !is_ignored,
                PairFilter::Ignored => is_ignored,
            };
            if !pass_filter {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            m.original.to_ascii_lowercase().contains(&query)
                || m.pseudonym.to_ascii_lowercase().contains(&query)
                || m.detector_type
                    .to_string()
                    .to_ascii_lowercase()
                    .contains(&query)
        })
        .map(|(idx, _)| idx)
        .collect();

    let sort_col = app.pairs.sort_col;
    let sort_asc = app.pairs.sort_asc;
    visible_indices.sort_by(|&a, &b| {
        let ma = &app.mappings[a];
        let mb = &app.mappings[b];
        let ord = match sort_col {
            SortColumn::Type => ma
                .detector_type
                .to_string()
                .cmp(&mb.detector_type.to_string()),
            SortColumn::Original => ma.original.cmp(&mb.original),
            SortColumn::Protected => ma.pseudonym.cmp(&mb.pseudonym),
        };
        if sort_asc { ord } else { ord.reverse() }
    });

    // Tier 2 Adaptive Context Toolbar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            // Visibility filter
            ui.selectable_value(
                &mut app.pairs.filter,
                PairFilter::All,
                app.i18n.t("pairs.filter_all"),
            );
            ui.selectable_value(
                &mut app.pairs.filter,
                PairFilter::Protected,
                app.i18n.t("pairs.filter_protected"),
            );
            ui.selectable_value(
                &mut app.pairs.filter,
                PairFilter::Ignored,
                app.i18n.t("pairs.filter_ignored"),
            );

            ui.separator();

            // Search box with quick clear
            let search_edit = egui::TextEdit::singleline(&mut app.pairs.search)
                .desired_width(220.0)
                .hint_text(app.i18n.t("pairs.search_placeholder"));
            ui.add(search_edit);
            if !app.pairs.search.is_empty()
                && ui
                    .small_button("✕")
                    .on_hover_text(app.i18n.t("pairs.clear_filter_tooltip"))
                    .clicked()
            {
                app.pairs.search.clear();
            }

            ui.separator();

            // Add manual pair toggle
            let add_btn_text = format!("➕ {}", app.i18n.t("pairs.btn_add_pair"));
            if ui
                .selectable_label(app.pairs.show_add_form, add_btn_text)
                .on_hover_text(app.i18n.t("pairs.btn_add_pair_tooltip"))
                .clicked()
            {
                app.pairs.show_add_form = !app.pairs.show_add_form;
            }

            ui.separator();

            // Batch selection & actions
            if ui
                .button(app.i18n.t("pairs.select_all"))
                .on_hover_text(app.i18n.t("pairs.select_all_tooltip"))
                .clicked()
            {
                for &idx in &visible_indices {
                    if let Some(m) = app.mappings.get(idx) {
                        app.pairs.selected_originals.insert(m.original.clone());
                    }
                }
            }

            if !app.pairs.selected_originals.is_empty() {
                if ui
                    .button(app.i18n.t("pairs.deselect_all"))
                    .on_hover_text(app.i18n.t("pairs.deselect_all_tooltip"))
                    .clicked()
                {
                    app.pairs.selected_originals.clear();
                }

                if ui
                    .button(format!(
                        "🚫 {} ({})",
                        app.i18n.t("pairs.btn_omit_selected"),
                        app.pairs.selected_originals.len()
                    ))
                    .on_hover_text(app.i18n.t("pairs.btn_omit_selected_tooltip"))
                    .clicked()
                {
                    apply_batch_omit(app, true);
                }

                if ui
                    .button(format!(
                        "🛡 {} ({})",
                        app.i18n.t("pairs.btn_reactivate_selected"),
                        app.pairs.selected_originals.len()
                    ))
                    .on_hover_text(app.i18n.t("pairs.btn_reactivate_selected_tooltip"))
                    .clicked()
                {
                    apply_batch_omit(app, false);
                }

                if ui
                    .button(
                        RichText::new(format!(
                            "🗑 {} ({})",
                            app.i18n.t("pairs.btn_delete_selected"),
                            app.pairs.selected_originals.len()
                        ))
                        .color(palette.danger),
                    )
                    .on_hover_text(app.i18n.t("pairs.btn_delete_selected_tooltip"))
                    .clicked()
                {
                    apply_batch_delete(app);
                }
            }
        });
    });

    // Optional inline Add Pair form
    if app.pairs.show_add_form {
        ui.add_space(6.0);
        render_add_pair_form(app, ui);
    }

    ui.add_space(8.0);

    if visible_indices.is_empty() {
        card_frame(palette).show(ui, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(app.i18n.t("pairs.no_pairs")).color(palette.text_muted));
            });
        });
        return;
    }

    let mut single_toggle_omit: Option<(String, bool)> = None;
    let mut single_delete: Option<String> = None;

    card_frame(palette).show(ui, |ui| {
        let available_height = ui.available_height().max(180.0);
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(available_height)
            .max_scroll_height(available_height)
            .column(Column::exact(34.0))
            .column(Column::initial(150.0).at_least(110.0))
            .column(Column::remainder().at_least(180.0))
            .column(Column::remainder().at_least(180.0))
            .column(Column::exact(130.0))
            .header(26.0, |mut header| {
                header.col(|ui| {
                    ui.strong(app.i18n.t("pairs.col_sel"));
                });
                header.col(|ui| {
                    let label = sort_header_label(
                        &app.i18n.t("pairs.col_type"),
                        SortColumn::Type,
                        app.pairs.sort_col,
                        app.pairs.sort_asc,
                    );
                    if ui.button(label).clicked() {
                        toggle_sort(&mut app.pairs, SortColumn::Type);
                    }
                });
                header.col(|ui| {
                    let label = sort_header_label(
                        &app.i18n.t("pairs.col_original"),
                        SortColumn::Original,
                        app.pairs.sort_col,
                        app.pairs.sort_asc,
                    );
                    if ui.button(label).clicked() {
                        toggle_sort(&mut app.pairs, SortColumn::Original);
                    }
                });
                header.col(|ui| {
                    let label = sort_header_label(
                        &app.i18n.t("pairs.col_protected"),
                        SortColumn::Protected,
                        app.pairs.sort_col,
                        app.pairs.sort_asc,
                    );
                    if ui.button(label).clicked() {
                        toggle_sort(&mut app.pairs, SortColumn::Protected);
                    }
                });
                header.col(|ui| {
                    ui.strong(app.i18n.t("pairs.col_actions"));
                });
            })
            .body(|body| {
                body.rows(26.0, visible_indices.len(), |mut row| {
                    let mapping_idx = visible_indices[row.index()];
                    let mapping = &app.mappings[mapping_idx];
                    let orig = mapping.original.clone();
                    let pseudo = mapping.pseudonym.clone();
                    let is_omitted = mapping.omitted || pseudo == "=";
                    let det_label = mapping.detector_type.to_string();

                    row.col(|ui| {
                        let mut checked = app.pairs.selected_originals.contains(&orig);
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                app.pairs.selected_originals.insert(orig.clone());
                            } else {
                                app.pairs.selected_originals.remove(&orig);
                            }
                        }
                    });

                    row.col(|ui| {
                        if is_omitted {
                            ui.label(
                                RichText::new(format!(
                                    "{det_label} · {}",
                                    app.i18n.t("pairs.status_ignored")
                                ))
                                .color(palette.warning),
                            );
                        } else {
                            ui.label(RichText::new(det_label).color(palette.accent));
                        }
                    });

                    row.col(|ui| {
                        let display = app.mask_sensitive(&orig);
                        ui.label(RichText::new(display.as_ref()).monospace());
                    });

                    row.col(|ui| {
                        if is_omitted {
                            ui.label(
                                RichText::new(app.i18n.t("pairs.omitted_note"))
                                    .italics()
                                    .color(palette.text_muted),
                            );
                        } else {
                            ui.label(RichText::new(&pseudo).monospace().color(palette.success));
                        }
                    });

                    row.col(|ui| {
                        if is_omitted {
                            if ui
                                .small_button(app.i18n.t("pairs.btn_reactivate_selected"))
                                .clicked()
                            {
                                single_toggle_omit = Some((orig.clone(), false));
                            }
                        } else if ui.small_button(app.i18n.t("pairs.btn_ignore")).clicked() {
                            single_toggle_omit = Some((orig.clone(), true));
                        }
                        if ui
                            .small_button(RichText::new("🗑").color(palette.danger))
                            .on_hover_text(app.i18n.t("pairs.delete_tooltip"))
                            .clicked()
                        {
                            single_delete = Some(orig.clone());
                        }
                    });
                });
            });
    });

    if let Some((orig, omit)) = single_toggle_omit {
        app.pairs.selected_originals.clear();
        app.pairs.selected_originals.insert(orig);
        apply_batch_omit(app, omit);
    }

    if let Some(orig) = single_delete {
        app.pairs.selected_originals.clear();
        app.pairs.selected_originals.insert(orig);
        apply_batch_delete(app);
    }
}

fn render_add_pair_form(app: &mut LexiApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(app.i18n.t("modals.add_pair_orig_label"));
            let orig_edit = egui::TextEdit::singleline(&mut app.pairs.new_original)
                .desired_width(210.0)
                .password(app.privacy_mode);
            ui.add(orig_edit);

            ui.label(app.i18n.t("pairs.col_protected"));
            ui.add(
                egui::TextEdit::singleline(&mut app.pairs.new_protected)
                    .desired_width(210.0)
                    .hint_text("= to omit"),
            );

            egui::ComboBox::from_id_salt("add_pair_detector_combo")
                .selected_text(app.pairs.new_detector.to_string())
                .show_ui(ui, |ui| {
                    for det in [
                        DetectorType::Custom("Manual".to_string()),
                        DetectorType::Email,
                        DetectorType::IPv4,
                        DetectorType::IPv6,
                        DetectorType::DomainFqdn,
                        DetectorType::Hostname,
                        DetectorType::SpanishDniNie,
                        DetectorType::CreditCard,
                        DetectorType::Telephone,
                        DetectorType::SecretKey,
                        DetectorType::GuidUuid,
                        DetectorType::GenericToken,
                    ] {
                        let label = det.to_string();
                        ui.selectable_value(&mut app.pairs.new_detector, det, label);
                    }
                });

            if ui
                .button(format!("💾 {}", app.i18n.t("modals.add_pair_save_btn")))
                .clicked()
            {
                add_manual_pair(app);
            }
        });
    });
}

fn add_manual_pair(app: &mut LexiApp) {
    let orig = app.pairs.new_original.trim().to_string();
    let pseudo = app.pairs.new_protected.trim().to_string();

    if orig.is_empty() || pseudo.is_empty() {
        app.set_status(
            StatusKind::Warning,
            app.i18n.t("status.pair_inputs_required"),
        );
        return;
    }

    // Strict uniqueness validation (Rule #6): protected value != "=" must not collide with another original.
    if pseudo != "="
        && app
            .mappings
            .iter()
            .any(|m| !m.omitted && m.pseudonym == pseudo && m.original != orig)
    {
        app.set_status(
            StatusKind::Error,
            app.i18n.t("status.duplicate_pseudonym_error"),
        );
        return;
    }

    let det = app.pairs.new_detector.clone();
    let new_mapping = Mapping::new(orig.clone(), pseudo, det);

    if let Some(existing) = app.mappings.iter_mut().find(|m| m.original == orig) {
        *existing = new_mapping;
    } else {
        app.mappings.push(new_mapping);
    }

    match app.save_active_vault() {
        Ok(()) => {
            app.pairs.new_original.clear();
            app.pairs.new_protected.clear();
            app.set_status(StatusKind::Success, app.i18n.t("status.pair_added_ok"));
        }
        Err(err) => {
            app.set_status(
                StatusKind::Error,
                format!("{} {err}", app.i18n.t("status.vault_save_mappings_error")),
            );
        }
    }
}

/// Applies omit or reactivate to all selected mappings and persists the vault ONCE.
fn apply_batch_omit(app: &mut LexiApp, omit: bool) {
    if app.pairs.selected_originals.is_empty() {
        return;
    }

    let selected = app.pairs.selected_originals.clone();
    let mut existing_pseudonyms: HashSet<String> = app
        .mappings
        .iter()
        .filter(|m| !m.omitted && m.pseudonym != "=")
        .map(|m| m.pseudonym.clone())
        .collect();
    let mut changed = 0usize;
    let mut next_idx = 1usize;

    for m in &mut app.mappings {
        if selected.contains(&m.original) {
            if omit {
                m.omitted = true;
                m.pseudonym = "=".to_string();
            } else {
                m.omitted = false;
                if m.pseudonym == "=" {
                    // Generate a deterministic unique fallback protected value when reactivating
                    let mut candidate = format!("TOKEN_{next_idx:04}");
                    while existing_pseudonyms.contains(&candidate) {
                        next_idx += 1;
                        candidate = format!("TOKEN_{next_idx:04}");
                    }
                    existing_pseudonyms.insert(candidate.clone());
                    m.pseudonym = candidate;
                }
            }
            changed += 1;
        }
    }

    app.pairs.selected_originals.clear();
    if changed == 0 {
        return;
    }

    match app.save_active_vault() {
        Ok(()) => {
            let msg = if omit {
                app.i18n.t("status.all_marked_omit")
            } else {
                app.i18n.t("status.all_reactivated_protect")
            };
            app.set_status(StatusKind::Success, format!("{msg} ({changed})"));
        }
        Err(err) => {
            app.set_status(
                StatusKind::Error,
                format!("{} {err}", app.i18n.t("status.vault_save_mappings_error")),
            );
        }
    }
}

/// Deletes all selected mappings in a single batch and persists the vault ONCE.
fn apply_batch_delete(app: &mut LexiApp) {
    if app.pairs.selected_originals.is_empty() {
        return;
    }
    let selected = app.pairs.selected_originals.clone();
    let before = app.mappings.len();
    app.mappings.retain(|m| !selected.contains(&m.original));
    app.pairs.selected_originals.clear();

    if app.mappings.len() == before {
        return;
    }

    match app.save_active_vault() {
        Ok(()) => app.set_status(
            StatusKind::Success,
            app.i18n.t("status.pairs_batch_deleted_ok"),
        ),
        Err(err) => app.set_status(
            StatusKind::Error,
            format!("{} {err}", app.i18n.t("status.pair_delete_error")),
        ),
    }
}

fn toggle_sort(state: &mut PairsState, col: SortColumn) {
    if state.sort_col == col {
        state.sort_asc = !state.sort_asc;
    } else {
        state.sort_col = col;
        state.sort_asc = true;
    }
}

fn sort_header_label(base: &str, col: SortColumn, active_col: SortColumn, asc: bool) -> String {
    if col == active_col {
        if asc {
            format!("{base} ▲")
        } else {
            format!("{base} ▼")
        }
    } else {
        base.to_string()
    }
}
