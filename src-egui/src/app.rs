//! Root `eframe::App` shell: Tier 1 Universal Top Bar, tab routing, modals, and persistent status bar.

use crate::i18n::I18n;
use crate::tabs;
use crate::theme::{Palette, apply_theme};
use eframe::egui::{self, Color32, RichText};
use lexishield::{
    FormatType, LexiConfig, Mapping, VaultFileInfo,
    config::load_config,
    load_mappings_auto, save_mappings_auto,
    vault::{change_vault_password, create_vault, delete_vault, list_vaults, restore_vault_backup},
};
use std::borrow::Cow;
use std::path::PathBuf;

/// Primary navigation tabs in the Tier 1 Universal Top Bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Transform,
    Pairs,
    Vaults,
    Watch,
    Config,
}

/// Visual severity for the persistent bottom status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Active modal dialog state.
#[derive(Debug, Clone, Default)]
pub enum ModalState {
    #[default]
    None,
    UnlockVault {
        vault_name: String,
        vault_path: PathBuf,
        password: String,
        error: Option<String>,
    },
    CreateVault {
        name: String,
        password: String,
        confirm: String,
        error: Option<String>,
    },
    ChangeVaultPassword {
        vault_name: String,
        is_encrypted: bool,
        current_password: String,
        new_password: String,
        confirm_password: String,
        error: Option<String>,
    },
    ConfirmDeleteVault {
        vault_name: String,
    },
    ConfirmRestoreBackup {
        vault_name: String,
    },
}

/// Main application state for the native LexiShield egui frontend.
pub struct LexiApp {
    pub config: LexiConfig,
    pub i18n: I18n,
    pub dark_mode: bool,
    pub privacy_mode: bool,
    pub active_tab: ActiveTab,
    pub show_help_modal: bool,
    pub modal: ModalState,

    pub active_vault_name: String,
    pub active_vault_path: Option<PathBuf>,
    pub active_vault_password: Option<String>,
    pub active_vault_encrypted: bool,
    pub active_vault_unlocked: bool,
    pub mappings: Vec<Mapping>,
    pub vaults: Vec<VaultFileInfo>,

    pub status_message: String,
    pub status_kind: StatusKind,
    pub last_elapsed_ms: Option<f64>,
    pub last_replacements: Option<usize>,
    pub last_format: Option<FormatType>,

    pub transform: tabs::transform::TransformState,
    pub pairs: tabs::pairs::PairsState,
    #[allow(dead_code)]
    pub vaults_tab: tabs::vaults::VaultsState,
    pub watch: tabs::watch::WatchState,
    pub config_tab: tabs::config::ConfigState,
}

impl LexiApp {
    /// Creates and initializes the application from `~/.lexishield/config.toml` and available vaults.
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = load_config(None);
        let i18n = I18n::new(&config.general.language);
        let dark_mode = !config.gui.theme.eq_ignore_ascii_case("light");
        let privacy_mode = config.gui.privacy_blur;
        let ready_msg = i18n.t("status.ready");
        let default_vault = config.vault.default_vault.clone();

        apply_theme(&cc.egui_ctx, dark_mode);

        let mut app = Self {
            config,
            i18n,
            dark_mode,
            privacy_mode,
            active_tab: ActiveTab::Transform,
            show_help_modal: false,
            modal: ModalState::None,
            active_vault_name: default_vault,
            active_vault_path: None,
            active_vault_password: None,
            active_vault_encrypted: false,
            active_vault_unlocked: false,
            mappings: Vec::new(),
            vaults: Vec::new(),
            status_message: ready_msg,
            status_kind: StatusKind::Info,
            last_elapsed_ms: None,
            last_replacements: None,
            last_format: None,
            transform: tabs::transform::TransformState::default(),
            pairs: tabs::pairs::PairsState::default(),
            vaults_tab: tabs::vaults::VaultsState,
            watch: tabs::watch::WatchState::default(),
            config_tab: tabs::config::ConfigState::default(),
        };

        app.refresh_vaults();
        app.bootstrap_initial_vault();
        app
    }

    /// Returns the semantic color palette for the current theme.
    #[must_use]
    pub fn palette(&self) -> Palette {
        Palette::for_mode(self.dark_mode)
    }

    /// Updates the persistent bottom status bar message and severity.
    pub fn set_status(&mut self, kind: StatusKind, msg: impl Into<String>) {
        self.status_kind = kind;
        self.status_message = msg.into();
    }

    /// Masks sensitive values when Privacy Mode is enabled.
    #[must_use]
    pub fn mask_sensitive<'a>(&self, value: &'a str) -> Cow<'a, str> {
        if self.privacy_mode && !value.is_empty() {
            Cow::Borrowed("••••••••")
        } else {
            Cow::Borrowed(value)
        }
    }

    /// Reloads the list of `.lexi` vaults from `~/.lexishield/`.
    pub fn refresh_vaults(&mut self) {
        match list_vaults() {
            Ok(list) => {
                self.vaults = list;
            }
            Err(err) => {
                log::warn!("Failed to list vaults: {err}");
                self.set_status(
                    StatusKind::Error,
                    format!("{} {err}", self.i18n.t("status.vault_open_error")),
                );
            }
        }
    }

    fn bootstrap_initial_vault(&mut self) {
        let candidate = self
            .vaults
            .iter()
            .find(|v| v.name == self.active_vault_name)
            .or_else(|| self.vaults.first())
            .cloned();

        if let Some(info) = candidate {
            self.active_vault_name = info.name.clone();
            self.active_vault_path = Some(PathBuf::from(&info.path));
            self.active_vault_encrypted = info.is_encrypted;
            if !info.is_encrypted {
                let _ = self.unlock_and_load_vault(info.name, PathBuf::from(info.path), None);
            } else {
                self.active_vault_unlocked = false;
                self.set_status(
                    StatusKind::Warning,
                    format!(
                        "{} {}",
                        self.i18n.t("status.vault_encrypted_prompt"),
                        self.active_vault_name
                    ),
                );
            }
        }
    }

    /// Selects a vault; opens the unlock modal if encrypted, or loads directly if plain.
    pub fn select_vault(&mut self, info: &VaultFileInfo) {
        let path = PathBuf::from(&info.path);
        if info.is_encrypted {
            self.modal = ModalState::UnlockVault {
                vault_name: info.name.clone(),
                vault_path: path,
                password: String::new(),
                error: None,
            };
        } else if let Err(err) = self.unlock_and_load_vault(info.name.clone(), path, None) {
            self.set_status(
                StatusKind::Error,
                format!("{} {err}", self.i18n.t("status.vault_open_error")),
            );
        }
    }

    /// Decrypts (if needed) and loads mappings from the specified vault file.
    pub fn unlock_and_load_vault(
        &mut self,
        vault_name: String,
        path: PathBuf,
        password: Option<String>,
    ) -> Result<(), String> {
        let loaded = load_mappings_auto(&path, password.as_deref()).map_err(|e| e.to_string())?;
        let count = loaded.len();
        self.active_vault_name = vault_name.clone();
        self.active_vault_path = Some(path);
        self.active_vault_encrypted = password.is_some();
        self.active_vault_password = password;
        self.active_vault_unlocked = true;
        self.mappings = loaded;
        self.pairs.selected_originals.clear();
        self.set_status(
            StatusKind::Success,
            format!(
                "{} {vault_name} ({count} {})",
                self.i18n.t("status.vault_loaded"),
                self.i18n.t("status.mappings_unit")
            ),
        );
        Ok(())
    }

    /// Persists the current in-memory mappings to the active vault using `save_mappings_auto`.
    pub fn save_active_vault(&mut self) -> Result<(), String> {
        let Some(path) = self.active_vault_path.clone() else {
            return Err("No active vault selected.".to_string());
        };
        if self.active_vault_encrypted && !self.active_vault_unlocked {
            return Err("Active vault is locked. Unlock it first.".to_string());
        }
        save_mappings_auto(&path, &self.mappings, self.active_vault_password.as_deref())
            .map_err(|e| e.to_string())?;
        self.refresh_vaults();
        Ok(())
    }

    fn render_tier1_top_bar(&mut self, ctx: &egui::Context) {
        let palette = self.palette();
        egui::TopBottomPanel::top("tier1_top_bar")
            .exact_height(42.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand badge
                    ui.label(
                        RichText::new("🛡 LexiShield")
                            .strong()
                            .size(15.0)
                            .color(palette.accent),
                    );
                    ui.separator();

                    // 5 Navigation Tabs
                    let tab_specs = [
                        (
                            ActiveTab::Transform,
                            format!("⇄ {}", self.i18n.t("tabs.studio")),
                        ),
                        (
                            ActiveTab::Pairs,
                            format!("🔑 {}", self.i18n.t("tabs.pairs")),
                        ),
                        (
                            ActiveTab::Vaults,
                            format!("🗄 {}", self.i18n.t("tabs.vaults")),
                        ),
                        (
                            ActiveTab::Watch,
                            format!("👀 {}", self.i18n.t("tabs.watch")),
                        ),
                        (
                            ActiveTab::Config,
                            format!("⚙ {}", self.i18n.t("tabs.config")),
                        ),
                    ];
                    for (tab, label) in tab_specs {
                        let selected = self.active_tab == tab;
                        let resp = ui.selectable_label(
                            selected,
                            if selected {
                                RichText::new(label).strong().color(palette.accent)
                            } else {
                                RichText::new(label)
                            },
                        );
                        if resp.clicked() {
                            self.active_tab = tab;
                            if tab == ActiveTab::Vaults {
                                self.refresh_vaults();
                            }
                        }
                    }

                    // Right-aligned global controls (Help `❔` anchored at far-right after theme toggle)
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Far-right Contextual Help anchor
                        if ui
                            .button("❔")
                            .on_hover_text(self.i18n.t("header.help_tooltip"))
                            .clicked()
                        {
                            self.show_help_modal = !self.show_help_modal;
                        }

                        // Dark/Light toggle
                        let theme_icon = if self.dark_mode { "🌙" } else { "☀" };
                        if ui
                            .button(theme_icon)
                            .on_hover_text(self.i18n.t("header.theme_toggle"))
                            .clicked()
                        {
                            self.dark_mode = !self.dark_mode;
                            apply_theme(ctx, self.dark_mode);
                        }

                        // Privacy Mask toggle
                        let priv_label = if self.privacy_mode {
                            RichText::new("👁").color(palette.warning)
                        } else {
                            RichText::new("👁").color(palette.text_muted)
                        };
                        let priv_tip = if self.privacy_mode {
                            self.i18n.t("studio.privacy_tooltip_active")
                        } else {
                            self.i18n.t("studio.privacy_tooltip_inactive")
                        };
                        if ui
                            .selectable_label(self.privacy_mode, priv_label)
                            .on_hover_text(priv_tip)
                            .clicked()
                        {
                            self.privacy_mode = !self.privacy_mode;
                        }

                        ui.separator();

                        // Active Vault indicator
                        let (vault_icon, vault_color) = if !self.active_vault_encrypted {
                            ("📄", palette.text_muted)
                        } else if self.active_vault_unlocked {
                            ("🔓", palette.success)
                        } else {
                            ("🔒", palette.warning)
                        };
                        let vault_text = format!("{vault_icon} {}", self.active_vault_name);
                        if ui
                            .button(RichText::new(vault_text).small().color(vault_color))
                            .on_hover_text(self.i18n.t("footer.active_vault_tooltip"))
                            .clicked()
                        {
                            if self.active_vault_encrypted && !self.active_vault_unlocked {
                                if let Some(path) = self.active_vault_path.clone() {
                                    self.modal = ModalState::UnlockVault {
                                        vault_name: self.active_vault_name.clone(),
                                        vault_path: path,
                                        password: String::new(),
                                        error: None,
                                    };
                                }
                            } else {
                                self.active_tab = ActiveTab::Vaults;
                                self.refresh_vaults();
                            }
                        }
                    });
                });
            });
    }

    fn render_status_bar(&self, ctx: &egui::Context) {
        let palette = self.palette();
        egui::TopBottomPanel::bottom("persistent_status_bar")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let dot_color = match self.status_kind {
                        StatusKind::Info => palette.accent,
                        StatusKind::Success => palette.success,
                        StatusKind::Warning => palette.warning,
                        StatusKind::Error => palette.danger,
                    };
                    ui.label(RichText::new("●").small().color(dot_color));
                    ui.label(RichText::new(&self.status_message).small());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let priv_badge = if self.privacy_mode {
                            RichText::new(format!("👁 {}", self.i18n.t("footer.privacy_protected")))
                                .small()
                                .color(palette.warning)
                        } else {
                            RichText::new(self.i18n.t("footer.privacy_normal"))
                                .small()
                                .color(palette.text_muted)
                        };
                        ui.label(priv_badge);
                        ui.separator();

                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                self.mappings.len(),
                                self.i18n.t("status.mappings_unit")
                            ))
                            .small()
                            .color(palette.text_muted),
                        );

                        if let (Some(ms), Some(repl)) =
                            (self.last_elapsed_ms, self.last_replacements)
                        {
                            ui.separator();
                            let fmt_txt = self
                                .last_format
                                .map_or_else(String::new, |f| format!("{f:?} · "));
                            ui.label(
                                RichText::new(format!("{fmt_txt}{repl} · {ms:.1} ms"))
                                    .small()
                                    .monospace()
                                    .color(palette.text_muted),
                            );
                        }
                    });
                });
            });
    }

    fn render_help_modal(&mut self, ctx: &egui::Context) {
        if !self.show_help_modal {
            return;
        }
        let palette = self.palette();
        let mut open = true;
        let mut close_clicked = false;

        egui::Window::new(format!("❔ {}", self.i18n.t("help.title")))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(self.i18n.t("help.subtitle"))
                        .small()
                        .color(palette.text_muted),
                );
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| match self.active_tab {
                        ActiveTab::Transform => {
                            ui.heading(self.i18n.t("help.studio_h4"));
                            ui.add_space(4.0);
                            ui.label(self.i18n.t("help.studio_p1"));
                            ui.add_space(8.0);
                            ui.strong(self.i18n.t("help.studio_workflow_title"));
                            for k in [
                                "help.studio_wf1",
                                "help.studio_wf2",
                                "help.studio_wf3",
                                "help.studio_wf5",
                                "help.studio_wf6",
                            ] {
                                ui.label(format!("• {}", self.i18n.t(k)));
                            }
                        }
                        ActiveTab::Pairs => {
                            ui.heading(self.i18n.t("help.pairs_h4"));
                            ui.add_space(4.0);
                            ui.label(self.i18n.t("help.pairs_p1"));
                            ui.add_space(8.0);
                            ui.strong(self.i18n.t("help.pairs_ops_title"));
                            for k in [
                                "help.pairs_op1",
                                "help.pairs_op2",
                                "help.pairs_op3",
                                "help.pairs_op4",
                            ] {
                                ui.label(format!("• {}", self.i18n.t(k)));
                            }
                        }
                        ActiveTab::Vaults => {
                            ui.heading(self.i18n.t("help.vaults_h4"));
                            ui.add_space(4.0);
                            ui.label(self.i18n.t("help.vaults_p1"));
                            ui.add_space(8.0);
                            ui.strong(self.i18n.t("help.pwd_h4"));
                            ui.label(self.i18n.t("help.pwd_p1"));
                            for k in ["help.pwd_r1", "help.pwd_r2", "help.pwd_r3"] {
                                ui.label(format!("• {}", self.i18n.t(k)));
                            }
                        }
                        ActiveTab::Watch => {
                            ui.heading(self.i18n.t("help.watch_h4"));
                            ui.add_space(4.0);
                            ui.label(self.i18n.t("help.watch_p1"));
                            ui.add_space(8.0);
                            ui.strong(self.i18n.t("help.watch_features_title"));
                            for k in [
                                "help.watch_feat1",
                                "help.watch_feat2",
                                "help.watch_feat3",
                                "help.watch_feat4",
                            ] {
                                ui.label(format!("• {}", self.i18n.t(k)));
                            }
                        }
                        ActiveTab::Config => {
                            ui.heading(self.i18n.t("help.config_h4"));
                            ui.add_space(4.0);
                            ui.label(self.i18n.t("help.config_p1"));
                            ui.add_space(6.0);
                            for k in [
                                "help.config_b1",
                                "help.config_b2",
                                "help.config_b3",
                                "help.config_b4",
                            ] {
                                ui.label(format!("• {}", self.i18n.t(k)));
                            }
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(self.i18n.t("help.config_persist_note"))
                                    .small()
                                    .color(palette.text_muted),
                            );
                        }
                    });

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(self.i18n.t("help.btn_understood")).clicked() {
                        close_clicked = true;
                    }
                });
            });

        if !open || close_clicked {
            self.show_help_modal = false;
        }
    }

    fn render_action_modals(&mut self, ctx: &egui::Context) {
        let palette = self.palette();
        let current_modal = std::mem::take(&mut self.modal);

        match current_modal {
            ModalState::None => {}
            ModalState::UnlockVault {
                vault_name,
                vault_path,
                mut password,
                mut error,
            } => {
                let mut keep_open = true;
                let mut submit = false;
                egui::Window::new(format!("🔒 {}", self.i18n.t("modals.unlock_title")))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(format!(
                            "{}: {vault_name}",
                            self.i18n.t("vaults.vault_name")
                        ));
                        ui.label(
                            RichText::new(self.i18n.t("modals.unlock_subtitle"))
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.add_space(6.0);

                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut password)
                                .password(true)
                                .desired_width(280.0)
                                .hint_text(self.i18n.t("modals.unlock_pwd_placeholder")),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }

                        if let Some(err_txt) = &error {
                            ui.label(RichText::new(err_txt).small().color(palette.danger));
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.t("modals.unlock_btn"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(palette.accent),
                                )
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button(self.i18n.t("common.cancel")).clicked() {
                                keep_open = false;
                            }
                        });
                    });

                if submit {
                    if password.trim().is_empty() {
                        error = Some(self.i18n.t("status.vault_enter_pwd_error"));
                    } else {
                        match self.unlock_and_load_vault(
                            vault_name.clone(),
                            vault_path.clone(),
                            Some(password.trim().to_string()),
                        ) {
                            Ok(()) => {
                                keep_open = false;
                            }
                            Err(err) => {
                                error = Some(err);
                            }
                        }
                    }
                }

                if keep_open {
                    self.modal = ModalState::UnlockVault {
                        vault_name,
                        vault_path,
                        password,
                        error,
                    };
                }
            }
            ModalState::CreateVault {
                mut name,
                mut password,
                mut confirm,
                mut error,
            } => {
                let mut keep_open = true;
                let mut submit = false;
                egui::Window::new(format!("➕ {}", self.i18n.t("modals.create_vault_title")))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(self.i18n.t("modals.create_vault_name_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut name)
                                .desired_width(300.0)
                                .hint_text(self.i18n.t("modals.create_vault_name_placeholder")),
                        );

                        ui.add_space(4.0);
                        ui.label(self.i18n.t("modals.enc_pwd_required_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut password)
                                .password(true)
                                .desired_width(300.0)
                                .hint_text(self.i18n.t("modals.create_vault_pwd_placeholder")),
                        );

                        ui.add_space(4.0);
                        ui.label(self.i18n.t("modals.vault_pwd_confirm_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut confirm)
                                .password(true)
                                .desired_width(300.0),
                        );

                        if let Some(err_txt) = &error {
                            ui.label(RichText::new(err_txt).small().color(palette.danger));
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.t("modals.create_vault_btn"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(palette.accent),
                                )
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button(self.i18n.t("common.cancel")).clicked() {
                                keep_open = false;
                            }
                        });
                    });

                if submit {
                    if name.trim().is_empty() {
                        error = Some(self.i18n.t("status.vault_name_required"));
                    } else if password.trim().is_empty() {
                        error = Some(self.i18n.t("modals.vault_pwd_new_required"));
                    } else if password != confirm {
                        error = Some(self.i18n.t("modals.vault_pwd_mismatch"));
                    } else {
                        match create_vault(name.trim(), Some(password.trim())) {
                            Ok(path) => {
                                let created_name = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(name.trim())
                                    .to_string();
                                self.refresh_vaults();
                                let _ = self.unlock_and_load_vault(
                                    created_name.clone(),
                                    path,
                                    Some(password.trim().to_string()),
                                );
                                self.set_status(
                                    StatusKind::Success,
                                    format!(
                                        "{} {created_name}",
                                        self.i18n.t("status.vault_created_ok")
                                    ),
                                );
                                keep_open = false;
                            }
                            Err(err) => {
                                error = Some(err.to_string());
                            }
                        }
                    }
                }

                if keep_open {
                    self.modal = ModalState::CreateVault {
                        name,
                        password,
                        confirm,
                        error,
                    };
                }
            }
            ModalState::ChangeVaultPassword {
                vault_name,
                is_encrypted,
                mut current_password,
                mut new_password,
                mut confirm_password,
                mut error,
            } => {
                let mut keep_open = true;
                let mut submit = false;
                let title = if is_encrypted {
                    self.i18n.t("modals.vault_pwd_change_title")
                } else {
                    self.i18n.t("modals.vault_pwd_set_title")
                };

                egui::Window::new(format!("🔑 {title}"))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(format!(
                            "{}: {vault_name}",
                            self.i18n.t("vaults.vault_name")
                        ));
                        ui.add_space(6.0);

                        if is_encrypted {
                            ui.label(self.i18n.t("modals.vault_pwd_current_label"));
                            ui.add(
                                egui::TextEdit::singleline(&mut current_password)
                                    .password(true)
                                    .desired_width(300.0),
                            );
                            ui.add_space(4.0);
                        }

                        ui.label(self.i18n.t("modals.vault_pwd_new_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut new_password)
                                .password(true)
                                .desired_width(300.0),
                        );

                        ui.add_space(4.0);
                        ui.label(self.i18n.t("modals.vault_pwd_confirm_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut confirm_password)
                                .password(true)
                                .desired_width(300.0),
                        );

                        if let Some(err_txt) = &error {
                            ui.label(RichText::new(err_txt).small().color(palette.danger));
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.t("common.save"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(palette.accent),
                                )
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button(self.i18n.t("common.cancel")).clicked() {
                                keep_open = false;
                            }
                        });
                    });

                if submit {
                    if is_encrypted && current_password.trim().is_empty() {
                        error = Some(self.i18n.t("modals.vault_pwd_current_required"));
                    } else if new_password.trim().is_empty() {
                        error = Some(self.i18n.t("modals.vault_pwd_new_required"));
                    } else if new_password != confirm_password {
                        error = Some(self.i18n.t("modals.vault_pwd_mismatch"));
                    } else {
                        let curr_opt = if is_encrypted {
                            Some(current_password.trim())
                        } else {
                            None
                        };
                        match change_vault_password(&vault_name, curr_opt, new_password.trim()) {
                            Ok(_) => {
                                if self.active_vault_name == vault_name {
                                    self.active_vault_encrypted = true;
                                    self.active_vault_password =
                                        Some(new_password.trim().to_string());
                                    self.active_vault_unlocked = true;
                                }
                                self.refresh_vaults();
                                self.set_status(
                                    StatusKind::Success,
                                    format!(
                                        "{} {vault_name}",
                                        self.i18n.t("status.vault_pwd_updated_ok")
                                    ),
                                );
                                keep_open = false;
                            }
                            Err(err) => {
                                error = Some(err.to_string());
                            }
                        }
                    }
                }

                if keep_open {
                    self.modal = ModalState::ChangeVaultPassword {
                        vault_name,
                        is_encrypted,
                        current_password,
                        new_password,
                        confirm_password,
                        error,
                    };
                }
            }
            ModalState::ConfirmDeleteVault { vault_name } => {
                let mut keep_open = true;
                egui::Window::new(format!("🗑 {}", self.i18n.t("common.delete")))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(self.i18n.t("status.vault_delete_confirm"));
                        ui.label(RichText::new(&vault_name).strong().color(palette.danger));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.t("common.delete"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(palette.danger),
                                )
                                .clicked()
                            {
                                match delete_vault(&vault_name) {
                                    Ok(()) => {
                                        if self.active_vault_name == vault_name {
                                            self.active_vault_path = None;
                                            self.active_vault_password = None;
                                            self.active_vault_unlocked = false;
                                            self.mappings.clear();
                                        }
                                        self.refresh_vaults();
                                        self.set_status(
                                            StatusKind::Success,
                                            format!(
                                                "{} {vault_name}",
                                                self.i18n.t("status.vault_deleted_ok")
                                            ),
                                        );
                                    }
                                    Err(err) => {
                                        self.set_status(
                                            StatusKind::Error,
                                            format!(
                                                "{} {err}",
                                                self.i18n.t("status.vault_delete_error")
                                            ),
                                        );
                                    }
                                }
                                keep_open = false;
                            }
                            if ui.button(self.i18n.t("common.cancel")).clicked() {
                                keep_open = false;
                            }
                        });
                    });

                if keep_open {
                    self.modal = ModalState::ConfirmDeleteVault { vault_name };
                }
            }
            ModalState::ConfirmRestoreBackup { vault_name } => {
                let mut keep_open = true;
                egui::Window::new("⏪ .bak")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(self.i18n.t("status.vault_restore_bak_confirm"));
                        ui.label(RichText::new(&vault_name).strong().color(palette.warning));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.t("common.confirm"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(palette.accent),
                                )
                                .clicked()
                            {
                                match restore_vault_backup(&vault_name) {
                                    Ok(restored_path) => {
                                        self.refresh_vaults();
                                        if self.active_vault_name == vault_name
                                            && self.active_vault_unlocked
                                        {
                                            let pwd = self.active_vault_password.clone();
                                            let _ = self.unlock_and_load_vault(
                                                vault_name.clone(),
                                                restored_path,
                                                pwd,
                                            );
                                        }
                                        self.set_status(
                                            StatusKind::Success,
                                            format!(
                                                "{} {vault_name}",
                                                self.i18n.t("status.vault_restored_bak_ok")
                                            ),
                                        );
                                    }
                                    Err(err) => {
                                        self.set_status(
                                            StatusKind::Error,
                                            format!(
                                                "{} {err}",
                                                self.i18n.t("status.backup_restore_error")
                                            ),
                                        );
                                    }
                                }
                                keep_open = false;
                            }
                            if ui.button(self.i18n.t("common.cancel")).clicked() {
                                keep_open = false;
                            }
                        });
                    });

                if keep_open {
                    self.modal = ModalState::ConfirmRestoreBackup { vault_name };
                }
            }
        }
    }
}

impl eframe::App for LexiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Non-blocking background worker polls
        tabs::transform::poll_worker(self, ctx);
        tabs::watch::poll_worker(self, ctx);

        // Tier 1 Universal Top Bar
        self.render_tier1_top_bar(ctx);

        // Persistent Bottom Status Bar
        self.render_status_bar(ctx);

        // Main Workspace (each tab renders its Tier 2 Adaptive Context Toolbar + content)
        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            ActiveTab::Transform => tabs::transform::render(self, ui),
            ActiveTab::Pairs => tabs::pairs::render(self, ui),
            ActiveTab::Vaults => tabs::vaults::render(self, ui),
            ActiveTab::Watch => tabs::watch::render(self, ui),
            ActiveTab::Config => tabs::config::render(self, ui),
        });

        // Modals
        self.render_help_modal(ctx);
        self.render_action_modals(ctx);
    }
}
