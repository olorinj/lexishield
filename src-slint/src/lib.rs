//! LexiShield Slint — Interfaz gráfica nativa declarativa en Rust puro.
//!
//! Comparte el motor `lexishield` sin WebView y está preparada para compilación
//! en escritorio (Linux/Windows/macOS) y móvil Android (`--features mobile`).

pub mod i18n_bridge;

use lexishield::clipboard::{get_clipboard_text, set_clipboard_text};
use lexishield::config::{
    LexiConfig, ensure_user_config_initialized, get_user_config_dir, get_user_config_path,
    load_config, reset_config, save_user_config,
};
use lexishield::crypto::{is_encrypted_vault, load_mappings_auto, save_mappings_auto};
use lexishield::vault::{
    change_vault_password, create_vault, list_vaults, normalize_vault_name, resolve_vault_path,
};
use lexishield::{DetectorType, FormatType, Mapping, ObfuscatorEngine};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

slint::include_modules!();

const MAX_WATCH_HISTORY: usize = 200;

struct AppState {
    config: LexiConfig,
    active_vault_name: String,
    active_vault_password: Option<String>,
    mappings: Vec<Mapping>,
    pairs_filter: i32,
    pairs_search: String,
    watch_history: VecDeque<WatchEntry>,
}

impl AppState {
    fn new() -> Self {
        let _ = ensure_user_config_initialized();
        let config = load_config(None);
        let active_vault_name = normalize_vault_name(&config.vault.default_vault);
        Self {
            config,
            active_vault_name,
            active_vault_password: None,
            mappings: Vec::new(),
            pairs_filter: 0,
            pairs_search: String::new(),
            watch_history: VecDeque::with_capacity(MAX_WATCH_HISTORY),
        }
    }

    fn active_vault_path(&self) -> Result<PathBuf, String> {
        let dir = get_user_config_dir().map_err(|e| e.to_string())?;
        resolve_vault_path(&dir, &self.active_vault_name).map_err(|e| e.to_string())
    }

    fn filtered_pair_items(&self) -> Vec<PairItem> {
        let query = self.pairs_search.trim().to_ascii_lowercase();
        let mut items: Vec<&Mapping> = self
            .mappings
            .iter()
            .filter(|m| match self.pairs_filter {
                1 => !m.omitted && m.pseudonym != "=",
                2 => m.omitted || m.pseudonym == "=",
                _ => true,
            })
            .filter(|m| {
                if query.is_empty() {
                    return true;
                }
                let dt = m.detector_type.to_string().to_ascii_lowercase();
                m.original.to_ascii_lowercase().contains(&query)
                    || m.pseudonym.to_ascii_lowercase().contains(&query)
                    || dt.contains(&query)
            })
            .collect();

        items.sort_by(|a, b| a.original.cmp(&b.original));
        items
            .into_iter()
            .map(|m| PairItem {
                detector_type: SharedString::from(m.detector_type.to_string()),
                original: SharedString::from(m.original.as_str()),
                pseudonym: SharedString::from(m.pseudonym.as_str()),
                omitted: m.omitted || m.pseudonym == "=",
            })
            .collect()
    }
}

fn format_from_index(idx: i32) -> FormatType {
    match idx {
        1 => FormatType::Json,
        2 => FormatType::Xml,
        3 => FormatType::Log,
        4 => FormatType::Plaintext,
        5 => FormatType::Idoc,
        _ => FormatType::Auto,
    }
}

fn current_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn set_status(weak: &Weak<AppWindow>, msg: impl Into<String>, is_error: bool) {
    let msg = msg.into();
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_message(SharedString::from(msg));
            ui.set_status_is_error(is_error);
        }
    });
}

fn set_busy(weak: &Weak<AppWindow>, busy: bool) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_busy(busy);
        }
    });
}

fn push_pairs_to_ui(weak: &Weak<AppWindow>, items: Vec<PairItem>) {
    let count = i32::try_from(items.len()).unwrap_or(i32::MAX);
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_pairs_total_count(count);
            ui.set_pairs_model(ModelRc::new(VecModel::from(items)));
        }
    });
}

fn push_vaults_to_ui(weak: &Weak<AppWindow>, vaults: Vec<VaultItem>) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_vaults_model(ModelRc::new(VecModel::from(vaults)));
        }
    });
}

fn load_vaults_items() -> Result<Vec<VaultItem>, String> {
    let list = list_vaults().map_err(|e| e.to_string())?;
    Ok(list
        .into_iter()
        .map(|v| VaultItem {
            name: SharedString::from(v.name),
            path: SharedString::from(v.path),
            size: SharedString::from(v.size_formatted),
            encrypted: v.is_encrypted,
            has_backup: v.has_backup,
        })
        .collect())
}

fn apply_language_labels(ui: &AppWindow, lang: &str) {
    let title = i18n_bridge::tr(lang, "app.window_title");
    if title != "app.window_title" {
        ui.set_status_message(SharedString::from(format!("Idioma activo: {lang}")));
    }
    let idx = i18n_bridge::SUPPORTED_LANGUAGES
        .iter()
        .position(|code| code.eq_ignore_ascii_case(lang))
        .unwrap_or(0);
    ui.set_language_index(i32::try_from(idx).unwrap_or(0));
}

fn contextual_help_for_tab(tab: i32) -> (&'static str, &'static str) {
    match tab {
        0 => (
            "Ayuda — Transformación",
            "Pega texto, logs, JSON, XML o IDoc en 'Texto claro' y pulsa '🛡️ ➔ Proteger' para sustituir entidades sensibles de forma biyectiva.\n\nPulsa '⮜ 🔄 Restaurar' para revertir el texto protegido a sus valores originales usando la bóveda activa.\n\nActiva el icono 👁️ (Modo Privacidad) para ocultar el texto en claro y todos los valores originales en pantalla.",
        ),
        1 => (
            "Ayuda — Pares",
            "Consulta, filtra (Todos / Protegidos / Ignorados) y busca todos los pares registrados en la bóveda activa.\n\nPuedes añadir pares manuales con validación de unicidad (dos originales distintos no pueden compartir el mismo valor protegido), marcar falsos positivos como Omitidos ('=') o eliminar entradas.",
        ),
        2 => (
            "Ayuda — Bóvedas",
            "Administra tus archivos de bóveda cifrados (.lexi) almacenados en ~/.lexishield/.\n\nCrea nuevas bóvedas con contraseña maestra obligatoria, selecciona la bóveda activa o cambia/establece la contraseña desde el botón 🔑 Contraseña.",
        ),
        3 => (
            "Ayuda — Monitor de portapapeles",
            "Vigila automáticamente el portapapeles del sistema en segundo plano en modo Proteger (Original ➔ Protegido) o Restaurar (Protegido ➔ Original).\n\nEl historial está acotado a las últimas 200 operaciones y respeta el Modo Privacidad (👁️).",
        ),
        _ => (
            "Ayuda — Ajustes",
            "Selecciona el idioma de la interfaz (es, en, fr, de, it, zh), inspecciona la ruta de config.toml y guarda o restablece la configuración global de LexiShield.",
        ),
    }
}

fn persist_mappings_if_possible(state: &Arc<Mutex<AppState>>) -> Result<(), String> {
    let (path, mappings, pwd) = {
        let guard = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            guard.active_vault_path()?,
            guard.mappings.clone(),
            guard.active_vault_password.clone(),
        )
    };

    if path.exists() {
        let encrypted = std::fs::read(&path)
            .map(|b| is_encrypted_vault(&b))
            .unwrap_or(false);
        if encrypted && pwd.is_none() {
            return Err(
                "La bóveda activa está cifrada: desbloquéala con 🔒 antes de guardar cambios."
                    .to_string(),
            );
        }
    }

    save_mappings_auto(&path, &mappings, pwd.as_deref()).map_err(|e| e.to_string())
}

/// Inicia la aplicación nativa Slint y ejecuta el bucle de eventos principal.
pub fn run_app() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Arc::new(Mutex::new(AppState::new()));
    let watch_running = Arc::new(AtomicBool::new(false));
    let watch_direction = Arc::new(AtomicU8::new(0));

    // Inicializar estado visual desde config.toml
    {
        let guard = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ui.set_active_vault_name(SharedString::from(guard.active_vault_name.as_str()));
        apply_language_labels(&ui, &guard.config.general.language);
        if let Ok(cfg_path) = get_user_config_path() {
            ui.set_config_path(SharedString::from(cfg_path.display().to_string()));
        }
    }

    // Carga inicial en segundo plano de bóvedas y mapeos si la bóveda activa no requiere contraseña
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        thread::spawn(move || {
            match load_vaults_items() {
                Ok(items) => push_vaults_to_ui(&weak, items),
                Err(err) => log::warn!("Could not list vaults at startup: {err}"),
            }

            let path_opt = {
                let guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.active_vault_path().ok()
            };
            if let Some(path) = path_opt
                && path.exists()
            {
                let encrypted = std::fs::read(&path)
                    .map(|b| is_encrypted_vault(&b))
                    .unwrap_or(false);
                if !encrypted {
                    match load_mappings_auto(&path, None) {
                        Ok(loaded) => {
                            let items = {
                                let mut guard = state
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard.mappings = loaded;
                                guard.filtered_pair_items()
                            };
                            push_pairs_to_ui(&weak, items);
                            let weak_u = weak.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_u.upgrade() {
                                    u.set_active_vault_unlocked(true);
                                }
                            });
                        }
                        Err(err) => log::warn!("Failed to load plain vault at startup: {err}"),
                    }
                } else {
                    set_status(
                        &weak,
                        "Bóveda cifrada: pulsa 🔒 en la barra superior para desbloquearla.",
                        false,
                    );
                }
            }
        });
    }

    // =========================================================================
    // CALLBACKS: TAB 0 — TRANSFORMACIÓN
    // =========================================================================
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_protect_text_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            let input = ui.get_clear_text().to_string();
            if input.trim().is_empty() {
                set_status(
                    &weak,
                    "Introduce texto en 'Texto claro' para proteger.",
                    true,
                );
                return;
            }
            let fmt = format_from_index(ui.get_format_index());
            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);
            set_busy(&weak_bg, true);

            thread::spawn(move || {
                let (cfg, existing_mappings) = {
                    let guard = state_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (guard.config.clone(), guard.mappings.clone())
                };

                let mut engine = ObfuscatorEngine::new(cfg);
                if let Err(err) = engine.manager.load_mappings(existing_mappings) {
                    set_busy(&weak_bg, false);
                    set_status(&weak_bg, format!("Error cargando mapeos: {err}"), true);
                    return;
                }

                if let Err(err) = engine.scan_and_register_mappings(&input) {
                    set_busy(&weak_bg, false);
                    set_status(&weak_bg, format!("Error escaneando texto: {err}"), true);
                    return;
                }

                match engine.obfuscate_text(&input, fmt) {
                    Ok((protected, report)) => {
                        let updated_mappings = engine.manager.get_mappings();
                        let pair_items = {
                            let mut guard = state_bg
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            guard.mappings = updated_mappings;
                            guard.filtered_pair_items()
                        };

                        let save_note = match persist_mappings_if_possible(&state_bg) {
                            Ok(()) => String::new(),
                            Err(e) => format!(" (aviso guardado: {e})"),
                        };

                        push_pairs_to_ui(&weak_bg, pair_items);
                        let weak_ui = weak_bg.clone();
                        let msg = format!(
                            "Protegido correctamente ({} sustituciones){save_note}",
                            report.replacements_applied
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = weak_ui.upgrade() {
                                u.set_protected_text(SharedString::from(protected));
                                u.set_busy(false);
                                u.set_status_message(SharedString::from(msg));
                                u.set_status_is_error(false);
                            }
                        });
                    }
                    Err(err) => {
                        set_busy(&weak_bg, false);
                        set_status(&weak_bg, format!("Error al proteger: {err}"), true);
                    }
                }
            });
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_restore_text_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            let input = ui.get_protected_text().to_string();
            if input.trim().is_empty() {
                set_status(
                    &weak,
                    "Introduce texto en 'Texto protegido' para restaurar.",
                    true,
                );
                return;
            }
            let fmt = format_from_index(ui.get_format_index());
            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);
            set_busy(&weak_bg, true);

            thread::spawn(move || {
                let (cfg, existing_mappings) = {
                    let guard = state_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (guard.config.clone(), guard.mappings.clone())
                };

                let mut engine = ObfuscatorEngine::new(cfg);
                if let Err(err) = engine.manager.load_mappings(existing_mappings) {
                    set_busy(&weak_bg, false);
                    set_status(&weak_bg, format!("Error cargando mapeos: {err}"), true);
                    return;
                }

                match engine.deobfuscate_text(&input, fmt) {
                    Ok((restored, report)) => {
                        let weak_ui = weak_bg.clone();
                        let msg = format!(
                            "Restaurado correctamente ({} sustituciones)",
                            report.replacements_applied
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = weak_ui.upgrade() {
                                u.set_clear_text(SharedString::from(restored));
                                u.set_busy(false);
                                u.set_status_message(SharedString::from(msg));
                                u.set_status_is_error(false);
                            }
                        });
                    }
                    Err(err) => {
                        set_busy(&weak_bg, false);
                        set_status(&weak_bg, format!("Error al restaurar: {err}"), true);
                    }
                }
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_clear_transform_clicked(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_clear_text(SharedString::new());
                ui.set_protected_text(SharedString::new());
                ui.set_status_message(SharedString::from("Paneles limpiados"));
                ui.set_status_is_error(false);
            }
        });
    }

    // =========================================================================
    // CALLBACKS: TAB 1 — PARES
    // =========================================================================
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pairs_filter_changed(move |filter| {
            let items = {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.pairs_filter = filter;
                guard.filtered_pair_items()
            };
            push_pairs_to_ui(&weak, items);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pairs_search_changed(move |query| {
            let items = {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.pairs_search = query.to_string();
                guard.filtered_pair_items()
            };
            push_pairs_to_ui(&weak, items);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_refresh_pairs_clicked(move || {
            let items = {
                let guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.filtered_pair_items()
            };
            push_pairs_to_ui(&weak, items);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_add_pair_clicked(move |detector_str, original, pseudonym| {
            let orig = original.trim().to_string();
            let pseudo = pseudonym.trim().to_string();
            if orig.is_empty() || pseudo.is_empty() {
                set_status(
                    &weak,
                    "Debes indicar tanto el valor original como el valor protegido.",
                    true,
                );
                return;
            }
            let detector = DetectorType::from_str(detector_str.as_str())
                .unwrap_or_else(|()| DetectorType::Custom("Manual".to_string()));

            let result = {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);

                // Invariante de unicidad de bóveda: impedir asignar el mismo valor protegido (!= "=")
                // a dos valores originales distintos.
                if pseudo != "="
                    && let Some(conflict) = guard
                        .mappings
                        .iter()
                        .find(|m| !m.omitted && m.pseudonym == pseudo && m.original != orig)
                {
                    Err(format!(
                        "Colisión: el valor protegido '{pseudo}' ya está asignado a '{}'.",
                        conflict.original
                    ))
                } else {
                    if let Some(existing) = guard.mappings.iter_mut().find(|m| m.original == orig) {
                        existing.pseudonym = pseudo.clone();
                        existing.omitted = pseudo == "=";
                        existing.detector_type = detector;
                    } else {
                        guard.mappings.push(Mapping::new(orig, pseudo, detector));
                    }
                    Ok(guard.filtered_pair_items())
                }
            };

            match result {
                Ok(items) => {
                    push_pairs_to_ui(&weak, items);
                    if let Some(u) = weak.upgrade() {
                        u.set_new_pair_original(SharedString::new());
                        u.set_new_pair_pseudonym(SharedString::new());
                    }
                    let state_bg = Arc::clone(&state);
                    let weak_bg = weak.clone();
                    thread::spawn(move || match persist_mappings_if_possible(&state_bg) {
                        Ok(()) => set_status(&weak_bg, "Par añadido y guardado en bóveda.", false),
                        Err(e) => {
                            set_status(&weak_bg, format!("Par añadido en memoria ({e})"), false)
                        }
                    });
                }
                Err(err) => set_status(&weak, err, true),
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_toggle_omit_pair(move |original| {
            let orig = original.to_string();
            let items = {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(m) = guard.mappings.iter_mut().find(|m| m.original == orig) {
                    if m.omitted || m.pseudonym == "=" {
                        m.omitted = false;
                        if m.pseudonym == "=" {
                            m.pseudonym = format!("PROTECTED_{:04X}", m.original.len());
                        }
                    } else {
                        m.omitted = true;
                        m.pseudonym = "=".to_string();
                    }
                }
                guard.filtered_pair_items()
            };
            push_pairs_to_ui(&weak, items);
            let state_bg = Arc::clone(&state);
            let weak_bg = weak.clone();
            thread::spawn(move || match persist_mappings_if_possible(&state_bg) {
                Ok(()) => set_status(&weak_bg, "Estado del par actualizado.", false),
                Err(e) => set_status(&weak_bg, format!("Actualizado en memoria ({e})"), false),
            });
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_delete_pair(move |original| {
            let orig = original.to_string();
            let items = {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.mappings.retain(|m| m.original != orig);
                guard.filtered_pair_items()
            };
            push_pairs_to_ui(&weak, items);
            let state_bg = Arc::clone(&state);
            let weak_bg = weak.clone();
            thread::spawn(move || match persist_mappings_if_possible(&state_bg) {
                Ok(()) => set_status(&weak_bg, "Par eliminado de la bóveda.", false),
                Err(e) => set_status(&weak_bg, format!("Eliminado en memoria ({e})"), false),
            });
        });
    }

    // =========================================================================
    // CALLBACKS: TAB 2 — BÓVEDAS & MODAL CONTRASEÑA (🔑)
    // =========================================================================
    {
        let weak = ui.as_weak();
        ui.on_refresh_vaults_clicked(move || {
            let weak_bg = weak.clone();
            thread::spawn(move || match load_vaults_items() {
                Ok(items) => {
                    push_vaults_to_ui(&weak_bg, items);
                    set_status(&weak_bg, "Lista de bóvedas actualizada.", false);
                }
                Err(err) => set_status(&weak_bg, format!("Error listando bóvedas: {err}"), true),
            });
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_select_vault_clicked(move |name| {
            let clean_name = normalize_vault_name(name.as_str());
            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);

            thread::spawn(move || {
                let path = match get_user_config_dir()
                    .and_then(|dir| resolve_vault_path(&dir, &clean_name))
                {
                    Ok(p) => p,
                    Err(e) => {
                        set_status(&weak_bg, format!("Error resolviendo bóveda: {e}"), true);
                        return;
                    }
                };

                let encrypted = std::fs::read(&path)
                    .map(|b| is_encrypted_vault(&b))
                    .unwrap_or(false);

                {
                    let mut guard = state_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.active_vault_name = clean_name.clone();
                    guard.active_vault_password = None;
                    guard.mappings.clear();
                }

                if encrypted {
                    let weak_ui = weak_bg.clone();
                    let vname = clean_name.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = weak_ui.upgrade() {
                            u.set_active_vault_name(SharedString::from(vname.as_str()));
                            u.set_active_vault_unlocked(false);
                            u.set_password_modal_vault(SharedString::from(vname));
                            u.set_password_modal_is_change(false);
                            u.set_password_modal_require_current(false);
                            u.set_password_current_input(SharedString::new());
                            u.set_password_new_input(SharedString::new());
                            u.set_show_password_modal(true);
                        }
                    });
                } else {
                    match load_mappings_auto(&path, None) {
                        Ok(loaded) => {
                            let items = {
                                let mut guard = state_bg
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard.mappings = loaded;
                                guard.filtered_pair_items()
                            };
                            push_pairs_to_ui(&weak_bg, items);
                            let weak_ui = weak_bg.clone();
                            let vname = clean_name.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_ui.upgrade() {
                                    u.set_active_vault_name(SharedString::from(vname));
                                    u.set_active_vault_unlocked(true);
                                    u.set_status_message(SharedString::from(
                                        "Bóveda seleccionada y cargada.",
                                    ));
                                    u.set_status_is_error(false);
                                }
                            });
                        }
                        Err(e) => {
                            set_status(&weak_bg, format!("Error al cargar bóveda: {e}"), true)
                        }
                    }
                }
            });
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_create_vault_clicked(move |name, password| {
            let name_s = name.trim().to_string();
            let pwd_s = password.trim().to_string();
            if name_s.is_empty() || pwd_s.is_empty() {
                set_status(
                    &weak,
                    "Indica un nombre y una contraseña maestra para crear la bóveda.",
                    true,
                );
                return;
            }
            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);
            set_busy(&weak_bg, true);

            thread::spawn(move || match create_vault(&name_s, Some(&pwd_s)) {
                Ok(_) => {
                    let clean_name = normalize_vault_name(&name_s);
                    {
                        let mut guard = state_bg
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.active_vault_name = clean_name.clone();
                        guard.active_vault_password = Some(pwd_s);
                        guard.mappings.clear();
                    }
                    if let Ok(items) = load_vaults_items() {
                        push_vaults_to_ui(&weak_bg, items);
                    }
                    push_pairs_to_ui(&weak_bg, Vec::new());
                    let weak_ui = weak_bg.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = weak_ui.upgrade() {
                            u.set_active_vault_name(SharedString::from(clean_name));
                            u.set_active_vault_unlocked(true);
                            u.set_new_vault_name(SharedString::new());
                            u.set_new_vault_password(SharedString::new());
                            u.set_busy(false);
                            u.set_status_message(SharedString::from(
                                "Bóveda cifrada creada y activada.",
                            ));
                            u.set_status_is_error(false);
                        }
                    });
                }
                Err(err) => {
                    set_busy(&weak_bg, false);
                    set_status(&weak_bg, format!("Error creando bóveda: {err}"), true);
                }
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_open_password_modal(move |vault_name, is_change, require_current| {
            if let Some(u) = weak.upgrade() {
                u.set_password_modal_vault(vault_name);
                u.set_password_modal_is_change(is_change);
                u.set_password_modal_require_current(require_current);
                u.set_password_current_input(SharedString::new());
                u.set_password_new_input(SharedString::new());
                u.set_show_password_modal(true);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_submit_password_modal(move |vault_name, current_pwd, new_pwd, is_change| {
            let vname = vault_name.to_string();
            let curr = current_pwd.trim().to_string();
            let next = new_pwd.trim().to_string();
            if next.is_empty() {
                set_status(&weak, "La contraseña no puede estar vacía.", true);
                return;
            }
            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);
            set_busy(&weak_bg, true);

            thread::spawn(move || {
                if is_change {
                    let curr_opt = if curr.is_empty() {
                        None
                    } else {
                        Some(curr.as_str())
                    };
                    match change_vault_password(&vname, curr_opt, &next) {
                        Ok(_) => {
                            {
                                let mut guard = state_bg
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if guard.active_vault_name == normalize_vault_name(&vname) {
                                    guard.active_vault_password = Some(next);
                                }
                            }
                            if let Ok(items) = load_vaults_items() {
                                push_vaults_to_ui(&weak_bg, items);
                            }
                            let weak_ui = weak_bg.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_ui.upgrade() {
                                    u.set_show_password_modal(false);
                                    u.set_password_current_input(SharedString::new());
                                    u.set_password_new_input(SharedString::new());
                                    u.set_busy(false);
                                    u.set_status_message(SharedString::from(
                                        "Contraseña de bóveda actualizada.",
                                    ));
                                    u.set_status_is_error(false);
                                }
                            });
                        }
                        Err(err) => {
                            set_busy(&weak_bg, false);
                            set_status(
                                &weak_bg,
                                format!("Error cambiando contraseña: {err}"),
                                true,
                            );
                        }
                    }
                } else {
                    let path = match get_user_config_dir()
                        .and_then(|dir| resolve_vault_path(&dir, &vname))
                    {
                        Ok(p) => p,
                        Err(e) => {
                            set_busy(&weak_bg, false);
                            set_status(&weak_bg, format!("Ruta de bóveda inválida: {e}"), true);
                            return;
                        }
                    };
                    match load_mappings_auto(&path, Some(&next)) {
                        Ok(loaded) => {
                            let items = {
                                let mut guard = state_bg
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard.active_vault_name = normalize_vault_name(&vname);
                                guard.active_vault_password = Some(next);
                                guard.mappings = loaded;
                                guard.filtered_pair_items()
                            };
                            push_pairs_to_ui(&weak_bg, items);
                            let weak_ui = weak_bg.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_ui.upgrade() {
                                    u.set_active_vault_unlocked(true);
                                    u.set_show_password_modal(false);
                                    u.set_password_current_input(SharedString::new());
                                    u.set_password_new_input(SharedString::new());
                                    u.set_busy(false);
                                    u.set_status_message(SharedString::from(
                                        "Bóveda desbloqueada correctamente.",
                                    ));
                                    u.set_status_is_error(false);
                                }
                            });
                        }
                        Err(err) => {
                            set_busy(&weak_bg, false);
                            set_status(
                                &weak_bg,
                                format!("No se pudo desbloquear la bóveda: {err}"),
                                true,
                            );
                        }
                    }
                }
            });
        });
    }

    // =========================================================================
    // CALLBACKS: TAB 3 — MONITOR DE PORTAPAPELES
    // =========================================================================
    {
        let watch_dir = Arc::clone(&watch_direction);
        ui.on_watch_direction_changed(move |dir| {
            watch_dir.store(u8::try_from(dir.max(0)).unwrap_or(0), Ordering::Relaxed);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_clear_watch_history_clicked(move || {
            {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.watch_history.clear();
            }
            if let Some(u) = weak.upgrade() {
                u.set_watch_history(ModelRc::new(VecModel::from(Vec::<WatchEntry>::new())));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let running_flag = Arc::clone(&watch_running);
        let dir_flag = Arc::clone(&watch_direction);

        ui.on_toggle_watch_clicked(move || {
            let currently_running = running_flag.load(Ordering::SeqCst);
            if currently_running {
                running_flag.store(false, Ordering::SeqCst);
                if let Some(u) = weak.upgrade() {
                    u.set_watch_running(false);
                }
                set_status(&weak, "Monitor de portapapeles detenido.", false);
                return;
            }

            running_flag.store(true, Ordering::SeqCst);
            if let Some(u) = weak.upgrade() {
                u.set_watch_running(true);
            }
            set_status(&weak, "Monitor de portapapeles iniciado.", false);

            let weak_bg = weak.clone();
            let state_bg = Arc::clone(&state);
            let running_bg = Arc::clone(&running_flag);
            let dir_bg = Arc::clone(&dir_flag);

            thread::spawn(move || {
                let mut last_seen = get_clipboard_text().unwrap_or_default();
                while running_bg.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(650));
                    let current = match get_clipboard_text() {
                        Ok(txt) => txt,
                        Err(err) => {
                            log::debug!("Clipboard poll warning: {err}");
                            continue;
                        }
                    };
                    if current.trim().is_empty() || current == last_seen {
                        continue;
                    }

                    let direction = dir_bg.load(Ordering::Relaxed);
                    let (cfg, existing_mappings) = {
                        let guard = state_bg
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        (guard.config.clone(), guard.mappings.clone())
                    };
                    let mut engine = ObfuscatorEngine::new(cfg);
                    if engine.manager.load_mappings(existing_mappings).is_err() {
                        last_seen = current;
                        continue;
                    }

                    let transform_res = if direction == 0 {
                        let _ = engine.scan_and_register_mappings(&current);
                        engine.obfuscate_text(&current, FormatType::Auto)
                    } else {
                        engine.deobfuscate_text(&current, FormatType::Auto)
                    };

                    if let Ok((output, report)) = transform_res {
                        if report.replacements_applied > 0 && output != current {
                            if let Err(err) = set_clipboard_text(&output) {
                                log::warn!("Clipboard write failed: {err}");
                            } else {
                                last_seen = output.clone();
                            }

                            let preview: String = output.chars().take(90).collect();
                            let entry = WatchEntry {
                                timestamp: SharedString::from(current_hms()),
                                direction: SharedString::from(if direction == 0 {
                                    "Original ➔ Protegido"
                                } else {
                                    "Protegido ➔ Original"
                                }),
                                preview: SharedString::from(preview.replace('\n', " ")),
                                replacements: i32::try_from(report.replacements_applied)
                                    .unwrap_or(i32::MAX),
                            };

                            let (history_vec, pair_items) = {
                                let mut guard = state_bg
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if direction == 0 {
                                    guard.mappings = engine.manager.get_mappings();
                                }
                                if guard.watch_history.len() >= MAX_WATCH_HISTORY {
                                    guard.watch_history.pop_back();
                                }
                                guard.watch_history.push_front(entry);
                                (
                                    guard.watch_history.iter().cloned().collect::<Vec<_>>(),
                                    guard.filtered_pair_items(),
                                )
                            };

                            if direction == 0 {
                                let _ = persist_mappings_if_possible(&state_bg);
                                push_pairs_to_ui(&weak_bg, pair_items);
                            }

                            let weak_ui = weak_bg.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(u) = weak_ui.upgrade() {
                                    u.set_watch_history(ModelRc::new(VecModel::from(history_vec)));
                                }
                            });
                        } else {
                            last_seen = current;
                        }
                    } else {
                        last_seen = current;
                    }
                }
            });
        });
    }

    // =========================================================================
    // CALLBACKS: TAB 4 — AJUSTES & AYUDA CONTEXTUAL (❔)
    // =========================================================================
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_language_changed(move |lang| {
            let lang_str = lang.to_string();
            {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.config.general.language = lang_str.clone();
            }
            if let Some(u) = weak.upgrade() {
                apply_language_labels(&u, &lang_str);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_save_settings_clicked(move || {
            let cfg = {
                let guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.config.clone()
            };
            match save_user_config(&cfg) {
                Ok(()) => set_status(&weak, "Configuración guardada en config.toml.", false),
                Err(err) => set_status(&weak, format!("Error guardando ajustes: {err}"), true),
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_reset_settings_clicked(move || match reset_config() {
            Ok(path) => {
                let reloaded = load_config(None);
                let lang = reloaded.general.language.clone();
                {
                    let mut guard = state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.config = reloaded;
                }
                if let Some(u) = weak.upgrade() {
                    apply_language_labels(&u, &lang);
                    u.set_config_path(SharedString::from(path.display().to_string()));
                }
                set_status(
                    &weak,
                    "Configuración restablecida a valores por defecto.",
                    false,
                );
            }
            Err(err) => set_status(&weak, format!("Error restableciendo ajustes: {err}"), true),
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_open_help_clicked(move |tab| {
            if let Some(u) = weak.upgrade() {
                let (title, body) = contextual_help_for_tab(tab);
                u.set_help_title(SharedString::from(title));
                u.set_help_body(SharedString::from(body));
                u.set_show_help(true);
            }
        });
    }

    let result = ui.run();
    watch_running.store(false, Ordering::SeqCst);
    result
}

/// Punto de entrada para Android (`cargo apk build --features mobile`).
#[cfg(all(target_os = "android", feature = "mobile"))]
#[unsafe(no_mangle)]
pub fn android_main(app: slint::android::AndroidApp) {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();
    if let Err(err) = slint::android::init(app) {
        log::error!("Failed to initialize Slint Android backend: {err}");
        return;
    }
    if let Err(err) = run_app() {
        log::error!("LexiShield Slint Android runtime error: {err}");
    }
}
