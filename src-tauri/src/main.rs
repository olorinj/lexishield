#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use lexishield::clipboard::{get_clipboard_text, set_clipboard_text};
use lexishield::config::load_config_with_rules;
use lexishield::crypto::{load_mappings_auto, save_mappings_auto};
use lexishield::encoded_content::{
    DecodeInspectResult, EncodedPayloadMode, inspect_and_expand_encoded,
};
use lexishield::engine::ObfuscatorEngine;
use lexishield::logger::{
    LogEntry, clear_logs, get_recent_logs, init_logger, is_debug_mode, set_debug_mode,
};
use lexishield::models::{DetectorType, FormatType, Mapping, ObfuscationReport};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{Emitter, Manager};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static SCAN_CANCELLED: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CurrentScanStatus {
    pub is_scanning: bool,
    pub current_file: String,
    pub files_scanned: usize,
    pub entities_found: usize,
}

static CURRENT_SCAN: OnceLock<Mutex<CurrentScanStatus>> = OnceLock::new();

fn get_current_scan_status() -> &'static Mutex<CurrentScanStatus> {
    CURRENT_SCAN.get_or_init(|| Mutex::new(CurrentScanStatus::default()))
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ScanProgressPayload {
    pub current_file: String,
    pub files_scanned: usize,
    pub entities_found: usize,
    #[serde(default)]
    pub new_items: Vec<DetectedItem>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct ObfuscateResponse {
    pub obfuscated_text: String,
    pub report: ObfuscationReport,
    pub mappings: Vec<Mapping>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DeobfuscateResponse {
    pub deobfuscated_text: String,
    pub report: ObfuscationReport,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DetectedItem {
    pub original: String,
    pub pseudonym: String,
    pub detector_type: String,
    pub omitted: bool,
}

#[tauri::command]
fn inspect_and_decode_encoded(text: String) -> Result<DecodeInspectResult, String> {
    Ok(inspect_and_expand_encoded(&text))
}

#[tauri::command]
async fn obfuscate_content(
    text: String,
    format_str: String,
    vault_path: Option<String>,
    password: Option<String>,
    encoded_mode: Option<String>,
    merge_chunks: Option<bool>,
) -> Result<ObfuscateResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut config = load_config_with_rules(None, None);
        if let Some(ref em) = encoded_mode {
            config.general.encoded_payload_mode = EncodedPayloadMode::parse_opt(em);
        }
        if let Some(mc) = merge_chunks {
            config.general.merge_encoded_chunks = mc;
        }
        let mut engine = ObfuscatorEngine::new(config);

        // Si se pasa una bóveda previa, cargar los mapeos existentes
        if let Some(ref path_str) = vault_path {
            let p = Path::new(path_str);
            if p.exists() {
                let existing =
                    load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?;
                engine
                    .manager
                    .load_mappings(existing)
                    .map_err(|e| e.to_string())?;
            }
        }

        // Escanear y registrar nuevos mapeos
        engine
            .scan_and_register_mappings(&text)
            .map_err(|e| e.to_string())?;

        let format = parse_format(&format_str);
        let (obfuscated, report) = engine
            .obfuscate_text(&text, format)
            .map_err(|e| e.to_string())?;
        let all_mappings = engine.manager.get_mappings();

        // Guardar en la bóveda si se especificó ruta
        if let Some(ref path_str) = vault_path {
            let p = Path::new(path_str);
            save_mappings_auto(p, &all_mappings, password.as_deref())
                .map_err(|e| e.to_string())?;
        }

        log::info!(
            "Studio: Texto ofuscado con éxito (formato: '{}', tokens reemplazados: {}, tiempo: {:.1} ms, bóveda: '{}')",
            format_str,
            report.replacements_applied,
            report.elapsed_ms,
            vault_path.as_deref().unwrap_or("ninguna")
        );

        Ok(ObfuscateResponse {
            obfuscated_text: obfuscated,
            report,
            mappings: all_mappings,
        })
    })
    .await
    .map_err(|e| format!("Error interno en hilo de trabajo: {e}"))?
}

#[tauri::command]
async fn deobfuscate_content(
    text: String,
    format_str: String,
    vault_path: Option<String>,
    password: Option<String>,
    custom_mappings: Option<Vec<Mapping>>,
    encoded_mode: Option<String>,
    merge_chunks: Option<bool>,
) -> Result<DeobfuscateResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut config = load_config_with_rules(None, None);
        if let Some(ref em) = encoded_mode {
            config.general.encoded_payload_mode = EncodedPayloadMode::parse_opt(em);
        }
        if let Some(mc) = merge_chunks {
            config.general.merge_encoded_chunks = mc;
        }
        let mut engine = ObfuscatorEngine::new(config);

        if let Some(mappings) = custom_mappings {
            engine
                .manager
                .load_mappings(mappings)
                .map_err(|e| e.to_string())?;
        } else if let Some(ref path_str) = vault_path {
            let p = Path::new(path_str);
            if !p.exists() {
                return Err("El archivo de bóveda o mapeos no existe".to_string());
            }
            let loaded = load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?;
            engine
                .manager
                .load_mappings(loaded)
                .map_err(|e| e.to_string())?;
        } else {
            return Err("Se requiere una bóveda o lista de mapeos para desofuscar".to_string());
        }

        let format = parse_format(&format_str);
        let (deobfuscated, report) = engine
            .deobfuscate_text(&text, format)
            .map_err(|e| e.to_string())?;

        log::info!(
            "Studio: Texto desofuscado (formato: '{}', tokens restaurados: {}, tiempo: {:.1} ms, bóveda: '{}')",
            format_str,
            report.replacements_applied,
            report.elapsed_ms,
            vault_path.as_deref().unwrap_or("memoria")
        );

        Ok(DeobfuscateResponse {
            deobfuscated_text: deobfuscated,
            report,
        })
    })
    .await
    .map_err(|e| format!("Error interno en hilo de trabajo: {e}"))?
}

#[derive(Serialize, Deserialize, Debug)]
pub struct ScanAuditResponse {
    pub files_scanned: usize,
    pub files_ignored: usize,
    pub total_entities: usize,
    pub items: Vec<DetectedItem>,
    pub summary_by_type: std::collections::HashMap<String, usize>,
    pub path_analyzed: String,
}

#[tauri::command]
async fn scan_content(
    content: String,
    vault_path: Option<String>,
    password: Option<String>,
    encoded_mode: Option<String>,
) -> Result<ScanAuditResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut config = load_config_with_rules(None, None);
        if let Some(ref em) = encoded_mode {
            config.general.encoded_payload_mode = EncodedPayloadMode::parse_opt(em);
        }
        let mut engine = ObfuscatorEngine::new(config);

        if let Some(ref vp) = vault_path
            && !vp.trim().is_empty()
        {
            let v_path = Path::new(vp);
            if v_path.exists()
                && let Ok(existing) = load_mappings_auto(v_path, password.as_deref())
            {
                let _ = engine.manager.load_mappings(existing);
            }
        }

        let detected = engine
            .scan_and_register_mappings(&content)
            .map_err(|e| e.to_string())?;
        let total = detected.len();

        let mut summary = std::collections::HashMap::new();
        for m in &detected {
            *summary.entry(m.detector_type.to_string()).or_insert(0) += 1;
        }

        let items: Vec<DetectedItem> = detected
            .into_iter()
            .map(|m| DetectedItem {
                original: m.original,
                pseudonym: m.pseudonym,
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            })
            .collect();

        Ok(ScanAuditResponse {
            files_scanned: 1,
            files_ignored: 0,
            total_entities: total,
            items,
            summary_by_type: summary,
            path_analyzed: "[Texto copiado]".to_string(),
        })
    })
    .await
    .map_err(|e| format!("Error interno en hilo de trabajo: {e}"))?
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DefaultVaultInfo {
    pub path: String,
    pub exists: bool,
    pub items: Vec<DetectedItem>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct VaultMetadata {
    pub path: String,
    pub exists: bool,
    pub is_encrypted: bool,
    pub is_unlocked: bool,
    pub items_count: usize,
    pub items: Vec<DetectedItem>,
}

#[tauri::command]
fn inspect_vault_file(path: String, password: Option<String>) -> Result<VaultMetadata, String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Ok(VaultMetadata {
            path,
            exists: false,
            is_encrypted: false,
            is_unlocked: false,
            items_count: 0,
            items: Vec::new(),
        });
    }

    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let encrypted = lexishield::crypto::is_encrypted_vault(&bytes);

    if !encrypted {
        // Formato JSON sin contraseña
        let mut mappings: Vec<Mapping> = serde_json::from_slice(&bytes).unwrap_or_default();
        for m in &mut mappings {
            m.detector_type = m.detector_type.normalize();
        }
        let items: Vec<DetectedItem> = mappings
            .into_iter()
            .map(|m| DetectedItem {
                original: m.original,
                pseudonym: m.pseudonym,
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            })
            .collect();
        let count = items.len();
        return Ok(VaultMetadata {
            path,
            exists: true,
            is_encrypted: false,
            is_unlocked: true,
            items_count: count,
            items,
        });
    }

    // Está cifrado (.lexi)
    if let Some(ref pwd) = password {
        match load_mappings_auto(p, Some(pwd)) {
            Ok(mappings) => {
                let items: Vec<DetectedItem> = mappings
                    .into_iter()
                    .map(|m| DetectedItem {
                        original: m.original,
                        pseudonym: m.pseudonym,
                        detector_type: m.detector_type.to_string(),
                        omitted: m.omitted,
                    })
                    .collect();
                let count = items.len();
                Ok(VaultMetadata {
                    path,
                    exists: true,
                    is_encrypted: true,
                    is_unlocked: true,
                    items_count: count,
                    items,
                })
            }
            Err(e) => Err(format!("Contraseña incorrecta o error al descifrar: {e}")),
        }
    } else {
        // Cifrado y sin contraseña suministrada aún
        Ok(VaultMetadata {
            path,
            exists: true,
            is_encrypted: true,
            is_unlocked: false,
            items_count: 0,
            items: Vec::new(),
        })
    }
}

#[tauri::command]
fn get_default_vault_info(password: Option<String>) -> Result<DefaultVaultInfo, String> {
    let p = lexishield::config::get_default_vault_path().map_err(|e| e.to_string())?;
    let path_str = p.to_string_lossy().to_string();
    let exists = p.exists();
    let mut items = Vec::new();

    if exists && let Ok(mappings) = load_mappings_auto(&p, password.as_deref()) {
        items = mappings
            .into_iter()
            .map(|m| DetectedItem {
                original: m.original,
                pseudonym: m.pseudonym,
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            })
            .collect();
    }

    Ok(DefaultVaultInfo {
        path: path_str,
        exists,
        items,
    })
}

#[tauri::command]
fn read_vault_file(path: String, password: Option<String>) -> Result<Vec<DetectedItem>, String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err("El archivo no existe".to_string());
    }
    let mappings = load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?;
    Ok(mappings
        .into_iter()
        .map(|m| DetectedItem {
            original: m.original,
            pseudonym: m.pseudonym,
            detector_type: m.detector_type.to_string(),
            omitted: m.omitted,
        })
        .collect())
}

#[tauri::command]
fn save_vault_file(
    path: String,
    password: Option<String>,
    items: Vec<DetectedItem>,
) -> Result<String, String> {
    let mappings: Vec<Mapping> = items
        .into_iter()
        .map(|it| Mapping {
            original: it.original,
            pseudonym: it.pseudonym,
            detector_type: it
                .detector_type
                .parse()
                .unwrap_or(DetectorType::Custom(it.detector_type)),
            omitted: it.omitted,
        })
        .collect();

    let p = Path::new(&path);
    save_mappings_auto(p, &mappings, password.as_deref()).map_err(|e| e.to_string())?;
    Ok("Bóveda guardada correctamente".to_string())
}

#[tauri::command]
fn get_system_clipboard() -> Result<String, String> {
    get_clipboard_text().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_system_clipboard(text: String) -> Result<(), String> {
    set_clipboard_text(&text).map_err(|e| e.to_string())
}

fn parse_format(f: &str) -> FormatType {
    match f.to_lowercase().as_str() {
        "json" => FormatType::Json,
        "xml" => FormatType::Xml,
        "log" => FormatType::Log,
        "plaintext" | "text" => FormatType::Plaintext,
        "idoc" | "sap-idoc" | "sap_idoc" => FormatType::Idoc,
        _ => FormatType::Auto,
    }
}

#[tauri::command]
fn check_pandoc_available() -> bool {
    std::process::Command::new("pandoc")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn export_office_to_md_with_pandoc(doc_path: &Path) -> Result<std::path::PathBuf, String> {
    let parent = doc_path.parent().unwrap_or(Path::new("."));
    let stem = doc_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("documento");
    let md_path = parent.join(format!("{stem}.md"));
    let media_dir = parent.join(stem);

    lexishield::validator::SyntaxValidator::validate_external_cli_path(doc_path)
        .map_err(|e| e.to_string())?;
    lexishield::validator::SyntaxValidator::validate_external_cli_path(&md_path)
        .map_err(|e| e.to_string())?;
    lexishield::validator::SyntaxValidator::validate_external_cli_path(&media_dir)
        .map_err(|e| e.to_string())?;

    let status = std::process::Command::new("pandoc")
        .arg("--wrap=none")
        .arg("-s")
        .arg(format!("--extract-media={}", media_dir.display()))
        .arg("-o")
        .arg(&md_path)
        .arg("--")
        .arg(doc_path)
        .status()
        .map_err(|e| format!("Error al ejecutar pandoc: {e}"))?;

    if !status.success() {
        return Err(format!(
            "Pandoc terminó con código de salida: {:?}",
            status.code()
        ));
    }
    Ok(md_path)
}

#[derive(Serialize)]
struct PlainExportReport {
    output_path: String,
    blocks_decoded: usize,
    format_detected: FormatType,
    bytes_written: usize,
}

#[tauri::command]
fn save_plain_decoded_file(
    input_path: String,
    output_path: String,
    format_str: Option<String>,
    merge_chunks: Option<bool>,
) -> Result<PlainExportReport, String> {
    let in_p = Path::new(&input_path);
    let out_p = Path::new(&output_path);
    if in_p == out_p {
        return Err(
            "La ruta de salida en plano no puede sobrescribir el archivo original.".to_string(),
        );
    }
    let bytes = std::fs::read(in_p).map_err(|e| e.to_string())?;
    let content = String::from_utf8_lossy(&bytes);
    let fmt = format_str.as_deref().map_or(FormatType::Auto, parse_format);
    let (plain, blocks_decoded, actual_fmt) =
        lexishield::export_plain_decoded_text(&content, fmt, merge_chunks.unwrap_or(false));
    std::fs::write(out_p, plain.as_bytes()).map_err(|e| e.to_string())?;
    Ok(PlainExportReport {
        output_path,
        blocks_decoded,
        format_detected: actual_fmt,
        bytes_written: plain.len(),
    })
}

#[tauri::command]
fn save_plain_decoded_text(
    text: String,
    output_path: String,
    format_str: Option<String>,
    merge_chunks: Option<bool>,
) -> Result<PlainExportReport, String> {
    let fmt = format_str.as_deref().map_or(FormatType::Auto, parse_format);
    let (plain, blocks_decoded, actual_fmt) =
        lexishield::export_plain_decoded_text(&text, fmt, merge_chunks.unwrap_or(false));
    std::fs::write(Path::new(&output_path), plain.as_bytes()).map_err(|e| e.to_string())?;
    Ok(PlainExportReport {
        output_path,
        blocks_decoded,
        format_detected: actual_fmt,
        bytes_written: plain.len(),
    })
}

#[tauri::command]
fn process_file_command(
    input_path: String,
    output_path: String,
    vault_path: Option<String>,
    password: Option<String>,
    reverse: bool,
    export_md: Option<bool>,
    force_resources: Option<bool>,
    protect_filename: Option<bool>,
    encoded_mode: Option<String>,
    merge_chunks: Option<bool>,
) -> Result<ObfuscationReport, String> {
    if !force_resources.unwrap_or(false)
        && let Ok(metrics) =
            lexishield::format_adapters::office_adapter::OfficeAdapter::inspect_zip_resources_from_path(
                Path::new(&input_path),
            )
        && metrics.requires_warning
    {
        let uncomp_mb = metrics.uncompressed_bytes / (1024 * 1024);
        let comp_mb = metrics.compressed_bytes / (1024 * 1024);
        let avail_str = metrics.available_memory_bytes.map_or_else(
            || "desconocida".to_string(),
            |b| format!("{} MB", b / (1024 * 1024)),
        );
        return Err(format!(
            "RESOURCE_WARNING:El archivo ({comp_mb} MB comprimido) requiere descomprimir ~{uncomp_mb} MB en memoria (ratio {:.1}:1, RAM disponible: {avail_str}). ¿Deseas continuar con el procesamiento en este equipo?",
            metrics.compression_ratio
        ));
    }

    let mut config = load_config_with_rules(None, None);
    if let Some(ref em) = encoded_mode {
        config.general.encoded_payload_mode = EncodedPayloadMode::parse_opt(em);
    }
    if let Some(mc) = merge_chunks {
        config.general.merge_encoded_chunks = mc;
    }
    let mut engine = ObfuscatorEngine::new(config);

    if let Some(ref path_str) = vault_path {
        let p = Path::new(path_str);
        if p.exists() {
            let loaded = load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?;
            engine
                .manager
                .load_mappings(loaded)
                .map_err(|e| e.to_string())?;
        }
    }

    if !reverse {
        engine
            .scan_file(Path::new(&input_path))
            .map_err(|e| e.to_string())?;
        if let Some(ref path_str) = vault_path {
            let p = Path::new(path_str);
            let all_mappings = engine.manager.get_mappings();
            save_mappings_auto(p, &all_mappings, password.as_deref()).map_err(|e| e.to_string())?;
        }
    }

    let effective_output_path = if protect_filename.unwrap_or(false) && !reverse {
        let p = Path::new(&output_path);
        let parent = p.parent().unwrap_or_else(|| Path::new(""));
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let file_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("archivo");

        let protected_stem = if let Some(m) = engine.manager.get_mapping(file_stem) {
            m.pseudonym.clone()
        } else {
            let id: u32 = rand::random::<u32>();
            format!("Protegido_{id:08X}")
        };

        let new_file_name = if ext.is_empty() {
            protected_stem
        } else {
            format!("{protected_stem}.{ext}")
        };
        parent.join(new_file_name).to_string_lossy().to_string()
    } else {
        output_path.clone()
    };

    let report = engine
        .process_file(
            Path::new(&input_path),
            Path::new(&effective_output_path),
            FormatType::Auto,
            reverse,
        )
        .map_err(|e| e.to_string())?;

    if export_md.unwrap_or(false) {
        let _ = export_office_to_md_with_pandoc(Path::new(&effective_output_path));
    }

    log::info!(
        "Studio: Archivo procesado (origen: '{}' -> destino: '{}', reversa: {}, tokens protegidos: {}, export_md: {})",
        input_path,
        effective_output_path,
        reverse,
        report.replacements_applied,
        export_md.unwrap_or(false)
    );

    Ok(report)
}

#[tauri::command]
fn reset_config_command() -> Result<String, String> {
    let path = lexishield::config::reset_config().map_err(|e| e.to_string())?;
    Ok(format!(
        "Configuración restablecida con éxito en: {}",
        path.display()
    ))
}

#[tauri::command]
fn clear_scan_cache_command() -> Result<(), String> {
    let mut cache = lexishield::cache::ScanCache::load();
    cache.clear().map_err(|e| e.to_string())
}

#[tauri::command]
fn scan_file_command(
    app: tauri::AppHandle,
    path: String,
    vault_path: Option<String>,
    password: Option<String>,
) -> Result<ScanAuditResponse, String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err("El archivo no existe".to_string());
    }

    let config = load_config_with_rules(None, None);
    let mut scan_cache = lexishield::cache::ScanCache::load();
    let current_rules_hash = lexishield::cache::ScanCache::compute_rules_hash(&config);

    let mut engine = ObfuscatorEngine::new(config);

    // Precargar bóveda activa si se especifica para reconocer entidades existentes
    if let Some(ref vp) = vault_path
        && !vp.trim().is_empty()
    {
        let v_path = Path::new(vp);
        if v_path.exists()
            && let Ok(existing) = load_mappings_auto(v_path, password.as_deref())
        {
            let _ = engine.manager.load_mappings(existing);
        }
    }

    let mut emitted_originals = std::collections::HashSet::new();
    let mut accumulated_new_items = Vec::new();
    let mut last_emit = std::time::Instant::now();
    let path_str = path.clone();

    let mut cb = |m: &lexishield::models::Mapping| {
        if !emitted_originals.contains(&m.original) {
            emitted_originals.insert(m.original.clone());
            accumulated_new_items.push(DetectedItem {
                original: m.original.clone(),
                pseudonym: m.pseudonym.clone(),
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            });

            if last_emit.elapsed().as_millis() >= 250 {
                let items_to_send = accumulated_new_items.clone();
                accumulated_new_items.clear();
                let _ = app.emit(
                    "scan-progress",
                    ScanProgressPayload {
                        current_file: path_str.clone(),
                        files_scanned: 1,
                        entities_found: emitted_originals.len(),
                        new_items: items_to_send,
                    },
                );
                last_emit = std::time::Instant::now();
            }
        }
    };

    let detected = engine
        .scan_file_with_cb(p, Some(&mut cb))
        .map_err(|e| e.to_string())?;
    let total = detected.len();

    scan_cache.record_file(p, current_rules_hash, total);
    let _ = scan_cache.save();

    let mut summary = std::collections::HashMap::new();
    for m in &detected {
        *summary.entry(m.detector_type.to_string()).or_insert(0) += 1;
    }

    let items: Vec<DetectedItem> = detected
        .into_iter()
        .map(|m| DetectedItem {
            original: m.original,
            pseudonym: m.pseudonym,
            detector_type: m.detector_type.to_string(),
            omitted: m.omitted,
        })
        .collect();

    log::info!(
        "Escáner: Archivo individual analizado '{}' -> {} tokens detectados",
        path,
        total
    );

    Ok(ScanAuditResponse {
        files_scanned: 1,
        files_ignored: 0,
        total_entities: total,
        items,
        summary_by_type: summary,
        path_analyzed: path,
    })
}

#[tauri::command]
fn cancel_scan_command() -> bool {
    SCAN_CANCELLED.store(true, Ordering::Relaxed);
    log::info!("Cancelación de escaneo solicitada por el usuario");
    true
}

#[tauri::command]
fn get_scan_progress() -> CurrentScanStatus {
    get_current_scan_status().lock().unwrap().clone()
}

#[tauri::command]
async fn scan_directory_command(
    app: tauri::AppHandle,
    dir_path: String,
    recursive: Option<bool>,
    no_git_ignore: Option<bool>,
    vault_path: Option<String>,
    password: Option<String>,
) -> Result<ScanAuditResponse, String> {
    use ignore::WalkBuilder;
    let base_dir_buf = std::path::PathBuf::from(&dir_path);
    if !base_dir_buf.exists() || !base_dir_buf.is_dir() {
        return Err("El directorio no existe o no es válido".to_string());
    }

    let is_recursive = recursive.unwrap_or(true);
    let git_ignore_active = !no_git_ignore.unwrap_or(false);

    log::info!(
        "Iniciando escaneo asíncrono de directorio: {} (recursivo: {}, git_ignore: {})",
        dir_path,
        is_recursive,
        git_ignore_active
    );
    SCAN_CANCELLED.store(false, Ordering::Relaxed);

    {
        let mut status = get_current_scan_status().lock().unwrap();
        status.is_scanning = true;
        status.current_file = "Iniciando recorrido...".to_string();
        status.files_scanned = 0;
        status.entities_found = 0;
    }

    tauri::async_runtime::spawn_blocking(move || {
        let config = load_config_with_rules(None, None);
        let mut scan_cache = lexishield::cache::ScanCache::load();
        let current_rules_hash = lexishield::cache::ScanCache::compute_rules_hash(&config);

        let ignore_cfg = config.ignore.clone();
        let mut engine = ObfuscatorEngine::new(config);

        // Precargar bóveda activa si se especifica para reconocer entidades existentes
        if let Some(ref vp) = vault_path
            && !vp.trim().is_empty()
        {
            let v_path = Path::new(vp);
            if v_path.exists()
                && let Ok(existing) = load_mappings_auto(v_path, password.as_deref())
            {
                let _ = engine.manager.load_mappings(existing);
            }
        }

        let ignored_dirs = ignore_cfg.ignored_directories.clone();
        let mut builder = WalkBuilder::new(&base_dir_buf);
        builder.add_custom_ignore_filename(".lexiignore");
        builder.hidden(true);
        builder.git_ignore(git_ignore_active);
        builder.git_global(git_ignore_active);
        builder.git_exclude(git_ignore_active);

        if !is_recursive {
            builder.max_depth(Some(1));
        }

        // Pruning eficiente: No descender en directorios ignorados como target, node_modules, dist, .git, etc.
        builder.filter_entry(move |entry| {
            if entry.file_type().is_some_and(|ft| ft.is_dir())
                && let Some(name) = entry.file_name().to_str()
                && ignored_dirs.iter().any(|d| d.eq_ignore_ascii_case(name))
            {
                return false;
            }
            true
        });

        let mut files_scanned = 0;
        let mut files_ignored = 0;
        let mut last_emit = std::time::Instant::now();
        let mut accumulated_new_items: Vec<DetectedItem> = Vec::new();
        let mut emitted_originals: std::collections::HashSet<String> = engine
            .manager
            .get_mappings()
            .into_iter()
            .map(|m| m.original)
            .collect();

        for result in builder.build() {
            if SCAN_CANCELLED.load(Ordering::Relaxed) {
                log::warn!("Escaneo cancelado por el usuario.");
                break;
            }

            if let Ok(entry) = result {
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str())
                        && ignore_cfg
                            .ignored_extensions
                            .iter()
                            .any(|e| e.eq_ignore_ascii_case(ext))
                    {
                        files_ignored += 1;
                        continue;
                    }

                    let rel_path = path.strip_prefix(&base_dir_buf).unwrap_or(path);
                    let path_str = rel_path.display().to_string();

                    // Comprobación híbrida en caché de 2 fases (Fast-path metadatos + Hash parcial)
                    let cache_check = scan_cache.check_file(path, current_rules_hash);
                    if let lexishield::cache::CacheCheckResult::Skip { entities_found: _ } =
                        cache_check
                    {
                        files_scanned += 1;
                        log::debug!("Caché HIT (Fase 1/2): {} (omitido re-análisis)", path_str);
                        continue;
                    }

                    if let Ok(mut status) = get_current_scan_status().lock() {
                        status.current_file = path_str.clone();
                        status.files_scanned = files_scanned;
                        status.entities_found = emitted_originals.len();
                    }

                    let app_clone = app.clone();
                    let p_str = path_str.clone();

                    let mut cb = |m: &lexishield::models::Mapping| {
                        if !emitted_originals.contains(&m.original) {
                            emitted_originals.insert(m.original.clone());
                            accumulated_new_items.push(DetectedItem {
                                original: m.original.clone(),
                                pseudonym: m.pseudonym.clone(),
                                detector_type: m.detector_type.to_string(),
                                omitted: m.omitted,
                            });

                            if last_emit.elapsed().as_millis() >= 250 {
                                let items_to_send = std::mem::take(&mut accumulated_new_items);
                                let _ = app_clone.emit(
                                    "scan-progress",
                                    ScanProgressPayload {
                                        current_file: p_str.clone(),
                                        files_scanned,
                                        entities_found: emitted_originals.len(),
                                        new_items: items_to_send,
                                    },
                                );
                                last_emit = std::time::Instant::now();
                            }
                        }
                    };

                    if engine.scan_file_with_cb(path, Some(&mut cb)).is_ok() {
                        files_scanned += 1;
                        let entities_now = engine.manager.count();
                        scan_cache.record_file(path, current_rules_hash, entities_now);
                        log::info!(
                            "Analizado: {} (Total entidades: {})",
                            path_str,
                            entities_now
                        );
                        if let Ok(mut status) = get_current_scan_status().lock() {
                            status.files_scanned = files_scanned;
                            status.entities_found = entities_now;
                        }
                    } else {
                        files_ignored += 1;
                    }

                    if last_emit.elapsed().as_millis() >= 250 {
                        let items_to_send = std::mem::take(&mut accumulated_new_items);
                        let _ = app.emit(
                            "scan-progress",
                            ScanProgressPayload {
                                current_file: path_str.clone(),
                                files_scanned,
                                entities_found: engine.manager.count(),
                                new_items: items_to_send,
                            },
                        );
                        last_emit = std::time::Instant::now();
                    }
                }
            }
        }

        let _ = scan_cache.save();

        let is_cancelled = SCAN_CANCELLED.load(Ordering::Relaxed);
        let final_status_msg = if is_cancelled {
            "Escaneo cancelado".to_string()
        } else {
            "Escaneo completado".to_string()
        };

        let entities_found = engine.manager.count();

        if let Ok(mut status) = get_current_scan_status().lock() {
            status.is_scanning = false;
            status.current_file = final_status_msg.clone();
            status.files_scanned = files_scanned;
            status.entities_found = entities_found;
        }

        let final_items = accumulated_new_items;
        let _ = app.emit(
            "scan-progress",
            ScanProgressPayload {
                current_file: final_status_msg,
                files_scanned,
                entities_found,
                new_items: final_items,
            },
        );

        let all_mappings = engine.manager.get_mappings();
        let mut summary = std::collections::HashMap::new();
        for m in &all_mappings {
            *summary.entry(m.detector_type.to_string()).or_insert(0) += 1;
        }

        let items: Vec<DetectedItem> = all_mappings
            .into_iter()
            .map(|m| DetectedItem {
                original: m.original,
                pseudonym: m.pseudonym,
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            })
            .collect();

        let total = items.len();
        log::info!(
            "Escaneo finalizado (cancelado={}). Analizados: {}, Ignorados: {}, Entidades: {}",
            is_cancelled,
            files_scanned,
            files_ignored,
            total
        );

        Ok(ScanAuditResponse {
            files_scanned,
            files_ignored,
            total_entities: total,
            items,
            summary_by_type: summary,
            path_analyzed: dir_path,
        })
    })
    .await
    .map_err(|e| format!("Error en tarea de escaneo asíncrona: {e}"))?
}

// -----------------------------------------------------------------------------
// Comandos de Gestión de Bóvedas .lexi
// -----------------------------------------------------------------------------

#[tauri::command]
fn list_all_vaults() -> Result<Vec<lexishield::models::VaultFileInfo>, String> {
    lexishield::vault::list_vaults().map_err(|e| e.to_string())
}

#[tauri::command]
fn create_vault_file(name: String, password: Option<String>) -> Result<String, String> {
    let path =
        lexishield::vault::create_vault(&name, password.as_deref()).map_err(|e| e.to_string())?;
    log::info!(
        "Bóvedas: Creada nueva bóveda '{}' ({})",
        name,
        path.display()
    );
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn rename_vault_file(old_name: String, new_name: String) -> Result<String, String> {
    let path = lexishield::vault::rename_vault(&old_name, &new_name).map_err(|e| e.to_string())?;
    log::info!(
        "Bóvedas: Bóveda renombrada de '{}' a '{}'",
        old_name,
        new_name
    );
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn delete_vault_file(name: String) -> Result<(), String> {
    lexishield::vault::delete_vault(&name).map_err(|e| e.to_string())?;
    log::info!("Bóvedas: Bóveda eliminada '{}'", name);
    Ok(())
}

#[tauri::command]
fn export_vault_file(name: String, dest_path: String) -> Result<(), String> {
    lexishield::vault::export_vault(&name, Path::new(&dest_path)).map_err(|e| e.to_string())?;
    log::info!("Bóvedas: Bóveda '{}' exportada a '{}'", name, dest_path);
    Ok(())
}

#[tauri::command]
fn import_vault_file(src_path: String, name: Option<String>) -> Result<String, String> {
    let path = lexishield::vault::import_vault(Path::new(&src_path), name.as_deref())
        .map_err(|e| e.to_string())?;
    log::info!(
        "Bóvedas: Bóveda importada desde '{}' como '{}'",
        src_path,
        path.display()
    );
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn restore_vault_backup_file(name: String) -> Result<String, String> {
    let path = lexishield::vault::restore_vault_backup(&name).map_err(|e| e.to_string())?;
    log::info!(
        "Bóvedas: Copia de seguridad restaurada para bóveda '{}'",
        name
    );
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn has_vault_backup_file(name: String) -> Result<bool, String> {
    lexishield::vault::has_vault_backup(&name).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_window_title(app: tauri::AppHandle, title: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        window.set_title(&title).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn change_vault_password_file(
    name: String,
    current_password: Option<String>,
    new_password: String,
) -> Result<String, String> {
    let path = lexishield::vault::change_vault_password(
        &name,
        current_password.as_deref(),
        &new_password,
    )
    .map_err(|e| e.to_string())?;
    log::info!(
        "Bóvedas: Contraseña actualizada correctamente para '{}'",
        name
    );
    Ok(path.to_string_lossy().to_string())
}

// -----------------------------------------------------------------------------
// Comandos de Copias de Seguridad Bzip2
// -----------------------------------------------------------------------------

#[tauri::command]
fn create_backup_file(
    output_path: Option<String>,
    password: Option<String>,
) -> Result<String, String> {
    let out_path = if let Some(p) = output_path {
        std::path::PathBuf::from(p)
    } else {
        let config_dir = lexishield::config::get_user_config_dir().map_err(|e| e.to_string())?;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        config_dir.join(format!("backup_lexishield_{ts}.tar.bz2"))
    };

    let res = lexishield::backup::create_backup(&out_path, password.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(res.to_string_lossy().to_string())
}

#[tauri::command]
fn restore_backup_file(input_path: String, password: Option<String>) -> Result<usize, String> {
    lexishield::backup::restore_backup(Path::new(&input_path), password.as_deref())
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Comandos de Gestión de Pares / Mapeos Individuales y en Lote
// -----------------------------------------------------------------------------

#[tauri::command]
fn update_mapping_pair(
    vault_path: String,
    password: Option<String>,
    original: String,
    pseudonym: String,
    detector_type: Option<String>,
) -> Result<Vec<DetectedItem>, String> {
    let p = Path::new(&vault_path);
    let mut mappings = if p.exists() {
        load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };

    let omitted = pseudonym == "=";
    if !omitted {
        if let Some(conflict) = mappings
            .iter()
            .find(|m| m.original != original && !m.omitted && m.pseudonym == pseudonym)
        {
            return Err(format!(
                "La sustitución '{}' ya está asignada a '{}'. Cada valor protegido debe ser único.",
                pseudonym, conflict.original
            ));
        }
    }
    let det_type = detector_type
        .map(|t| t.parse().unwrap_or(DetectorType::Custom(t)))
        .unwrap_or(DetectorType::GenericToken);

    let mut found = false;
    for m in &mut mappings {
        if m.original == original {
            m.pseudonym = pseudonym.clone();
            m.omitted = omitted;
            m.detector_type = det_type.clone();
            found = true;
            break;
        }
    }
    log::info!(
        "Pares: Actualizado par de tokens en bóveda '{}' ([REDACTED] -> '{}', detector: '{}', omitido: {})",
        vault_path,
        pseudonym,
        det_type,
        omitted
    );

    if !found {
        mappings.push(Mapping {
            original,
            pseudonym,
            detector_type: det_type,
            omitted,
        });
    }

    save_mappings_auto(p, &mappings, password.as_deref()).map_err(|e| e.to_string())?;

    Ok(mappings
        .into_iter()
        .map(|m| DetectedItem {
            original: m.original,
            pseudonym: m.pseudonym,
            detector_type: m.detector_type.to_string(),
            omitted: m.omitted,
        })
        .collect())
}

#[derive(Serialize, Deserialize, Debug)]
pub struct BatchPairUpdate {
    pub original: String,
    pub pseudonym: String,
    pub detector_type: Option<String>,
}

#[tauri::command]
async fn batch_update_mapping_pairs(
    vault_path: String,
    password: Option<String>,
    updates: Vec<BatchPairUpdate>,
) -> Result<Vec<DetectedItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&vault_path);
        let mut mappings = if p.exists() {
            load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };

        for upd in updates {
            let omitted = upd.pseudonym == "=";
            if !omitted
                && mappings.iter().any(|m| {
                    m.original != upd.original && !m.omitted && m.pseudonym == upd.pseudonym
                })
            {
                return Err(format!(
                    "La sustitución '{}' ya está asignada a otro valor original. Cada valor protegido debe ser único.",
                    upd.pseudonym
                ));
            }
            let det_type = upd
                .detector_type
                .map(|t| t.parse().unwrap_or(DetectorType::Custom(t)))
                .unwrap_or(DetectorType::GenericToken);

            let mut found = false;
            for m in &mut mappings {
                if m.original == upd.original {
                    m.pseudonym = upd.pseudonym.clone();
                    m.omitted = omitted;
                    m.detector_type = det_type.clone();
                    found = true;
                    break;
                }
            }
            if !found {
                mappings.push(Mapping {
                    original: upd.original,
                    pseudonym: upd.pseudonym,
                    detector_type: det_type,
                    omitted,
                });
            }
        }

        log::info!(
            "Pares: Actualización en lote completada en bóveda '{}' (total pares: {})",
            vault_path,
            mappings.len()
        );

        save_mappings_auto(p, &mappings, password.as_deref()).map_err(|e| e.to_string())?;

        Ok(mappings
            .into_iter()
            .map(|m| DetectedItem {
                original: m.original,
                pseudonym: m.pseudonym,
                detector_type: m.detector_type.to_string(),
                omitted: m.omitted,
            })
            .collect())
    })
    .await
    .map_err(|e| format!("Error interno en hilo de trabajo: {e}"))?
}

struct TrayMenuState {
    show_item: tauri::menu::MenuItem<tauri::Wry>,
    quit_item: tauri::menu::MenuItem<tauri::Wry>,
}

#[tauri::command]
fn update_tray_labels(
    state: tauri::State<'_, TrayMenuState>,
    show_label: String,
    quit_label: String,
) -> Result<(), String> {
    let _ = state.show_item.set_text(&show_label);
    let _ = state.quit_item.set_text(&quit_label);
    Ok(())
}

#[tauri::command]
fn delete_mapping_pairs(
    vault_path: String,
    password: Option<String>,
    originals: Vec<String>,
) -> Result<Vec<DetectedItem>, String> {
    let p = Path::new(&vault_path);
    if !p.exists() {
        return Err("El archivo de bóveda no existe".to_string());
    }

    let mut mappings = load_mappings_auto(p, password.as_deref()).map_err(|e| e.to_string())?;
    let count_before = mappings.len();
    mappings.retain(|m| !originals.contains(&m.original));
    let deleted_count = count_before - mappings.len();
    save_mappings_auto(p, &mappings, password.as_deref()).map_err(|e| e.to_string())?;

    log::info!(
        "Pares: Eliminados {} tokens de la bóveda '{}'",
        deleted_count,
        vault_path
    );

    Ok(mappings
        .into_iter()
        .map(|m| DetectedItem {
            original: m.original,
            pseudonym: m.pseudonym,
            detector_type: m.detector_type.to_string(),
            omitted: m.omitted,
        })
        .collect())
}

// -----------------------------------------------------------------------------
// Comandos de Portapapeles y Configuración
// -----------------------------------------------------------------------------

#[tauri::command]
fn clear_system_clipboard() -> Result<(), String> {
    lexishield::clipboard::clear_clipboard()?;
    log::info!("Portapapeles: Portapapeles del sistema vaciado por el usuario");
    Ok(())
}

#[tauri::command]
fn get_app_settings() -> Result<lexishield::config::LexiConfig, String> {
    Ok(lexishield::config::load_config_with_rules(None, None))
}

#[tauri::command]
fn save_app_settings(config: lexishield::config::LexiConfig) -> Result<(), String> {
    lexishield::config::save_user_config(&config).map_err(|e| e.to_string())?;
    log::info!("Configuración: Ajustes guardados correctamente en ~/.lexishield/config.toml");
    Ok(())
}

#[tauri::command]
fn get_ignored_domains() -> Result<Vec<String>, String> {
    let config = load_config_with_rules(None, None);
    Ok(config.ignore.ignored_domains)
}

#[tauri::command]
fn save_ignored_domains(domains: Vec<String>) -> Result<(), String> {
    // 1. Guardar en ~/.lexishield/ignored_domains.txt
    lexishield::config::save_ignored_domains_to_file(&domains).map_err(|e| e.to_string())?;

    // 2. Sincronizar y persistir en ~/.lexishield/config.toml
    let mut config = load_config_with_rules(None, None);
    config.ignore.ignored_domains = domains;
    lexishield::config::save_user_config(&config).map_err(|e| e.to_string())?;

    log::info!(
        "Configuración: URLs y dominios ignorados sincronizados en ignored_domains.txt y config.toml"
    );
    Ok(())
}

#[tauri::command]
fn get_debug_mode() -> bool {
    is_debug_mode()
}

#[tauri::command]
fn set_debug_mode_command(enabled: bool) -> bool {
    set_debug_mode(enabled);
    enabled
}

#[tauri::command]
fn get_debug_logs(limit: Option<usize>) -> Vec<LogEntry> {
    get_recent_logs(limit)
}

#[tauri::command]
fn clear_debug_logs() -> Result<(), String> {
    clear_logs();
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DetectorLearningResponse {
    pub store: lexishield::learning::DetectorLearningStore,
    pub file_path: String,
    pub shareable_json: String,
}

fn build_learning_response(
    store: lexishield::learning::DetectorLearningStore,
    path: &Path,
) -> Result<DetectorLearningResponse, String> {
    let shareable_json = lexishield::learning::build_shareable_learning_json(&store, None)
        .map_err(|e| e.to_string())?;
    Ok(DetectorLearningResponse {
        store,
        file_path: path.display().to_string(),
        shareable_json,
    })
}

#[tauri::command]
fn get_detector_learning() -> Result<DetectorLearningResponse, String> {
    let (store, path) = lexishield::learning::load_learning_store().map_err(|e| e.to_string())?;
    build_learning_response(store, &path)
}

#[tauri::command]
fn record_detector_feedback(
    raw_value: String,
    auto_predicted: String,
    user_confirmed: String,
) -> Result<DetectorLearningResponse, String> {
    let (store, path) = lexishield::learning::record_user_detector_feedback(
        &raw_value,
        &auto_predicted,
        &user_confirmed,
    )
    .map_err(|e| e.to_string())?;
    log::info!(
        "Aprendizaje: Patrón estructural actualizado (predicho: '{}', confirmado: '{}', total reglas: {})",
        auto_predicted,
        user_confirmed,
        store.rules.len()
    );
    build_learning_response(store, &path)
}

#[tauri::command]
fn export_detector_learning(
    dest_path: String,
    selected_skeletons: Option<Vec<String>>,
) -> Result<String, String> {
    let out = lexishield::learning::export_user_detector_learning(
        Path::new(&dest_path),
        selected_skeletons.as_deref(),
    )
    .map_err(|e| e.to_string())?;
    log::info!(
        "Aprendizaje: Reglas estructurales sin PII exportadas a '{}'",
        out.display()
    );
    Ok(out.display().to_string())
}

#[tauri::command]
fn clear_detector_learning(
    skeleton_compact: Option<String>,
) -> Result<DetectorLearningResponse, String> {
    let (store, path) =
        lexishield::learning::clear_user_detector_learning(skeleton_compact.as_deref())
            .map_err(|e| e.to_string())?;
    log::info!(
        "Aprendizaje: Almacén actualizado (reglas restantes: {})",
        store.rules.len()
    );
    build_learning_response(store, &path)
}

#[tauri::command]
fn is_directory(path: String) -> bool {
    Path::new(&path).is_dir()
}

fn main() {
    init_logger();
    tauri::Builder::default()
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png")) {
                    let _ = window.set_icon(icon);
                }
                // Clamping dinámico de altura de ventana respecto a la pantalla actual:
                // min(800, screen_height - 100px) para evitar recortes en portátiles 768p
                if let Ok(Some(monitor)) = window.current_monitor() {
                    let scale = monitor.scale_factor().max(1.0);
                    let screen_h_logical = (monitor.size().height as f64 / scale).round() as u32;
                    let screen_w_logical = (monitor.size().width as f64 / scale).round() as u32;
                    let clamped_h = 800u32.min(screen_h_logical.saturating_sub(100)).max(540);
                    let clamped_w = 1200u32.min(screen_w_logical.saturating_sub(60)).max(900);
                    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
                        f64::from(clamped_w),
                        f64::from(clamped_h),
                    )));
                }
                #[cfg(target_os = "linux")]
                {
                    // En Wayland (KDE Plasma/GNOME), el servidor de ventanas resuelve el icono
                    // a traves de la asociacion de app_id / StartupWMClass con los iconos del usuario.
                    if let Some(data_dir) = dirs::data_dir() {
                        let icons_dir = data_dir.join("icons/hicolor/128x128/apps");
                        let apps_dir = data_dir.join("applications");
                        let _ = std::fs::create_dir_all(&icons_dir);
                        let _ = std::fs::create_dir_all(&apps_dir);

                        let icon_bytes = include_bytes!("../icons/128x128.png");
                        let _ = std::fs::write(icons_dir.join("lexishield-tauri.png"), icon_bytes);
                        let _ = std::fs::write(icons_dir.join("com.lexishield.desktop.png"), icon_bytes);

                        let desktop_file = apps_dir.join("com.lexishield.desktop.desktop");
                        if !desktop_file.exists() {
                            let content = "[Desktop Entry]\nType=Application\nName=LexiShield\nExec=lexishield-tauri\nIcon=com.lexishield.desktop\nStartupWMClass=com.lexishield.desktop\nTerminal=false\nCategories=Utility;Security;\n";
                            let _ = std::fs::write(desktop_file, content);
                        }
                    }
                }
            }

            // Configurar icono en la bandeja del sistema (System Tray junto al reloj)
            let quit_i = tauri::menu::MenuItem::with_id(app, "tray_quit", "Salir de LexiShield", true, None::<&str>)?;
            let show_i = tauri::menu::MenuItem::with_id(app, "tray_show", "Mostrar LexiShield", true, None::<&str>)?;
            let tray_menu = tauri::menu::Menu::with_items(app, &[&show_i, &quit_i])?;
            app.manage(TrayMenuState {
                show_item: show_i.clone(),
                quit_item: quit_i.clone(),
            });

            if let Ok(tray_icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png")) {
                let _tray = tauri::tray::TrayIconBuilder::new()
                    .icon(tray_icon)
                    .tooltip("LexiShield")
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "tray_quit" => {
                            app.exit(0);
                        }
                        "tray_show" => {
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.show();
                                let _ = window.unminimize();
                                let _ = window.set_focus();
                            }
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let tauri::tray::TrayIconEvent::Click {
                            button: tauri::tray::MouseButton::Left,
                            button_state: tauri::tray::MouseButtonState::Up,
                            ..
                        } = event
                        {
                            let app = tray.app_handle();
                            if let Some(window) = app.get_webview_window("main") {
                                if window.is_visible().unwrap_or(false) {
                                    if window.is_minimized().unwrap_or(false) {
                                        let _ = window.unminimize();
                                        let _ = window.set_focus();
                                    } else {
                                        let _ = window.hide();
                                    }
                                } else {
                                    let _ = window.show();
                                    let _ = window.unminimize();
                                    let _ = window.set_focus();
                                }
                            }
                        }
                    })
                    .build(app)?;
            }

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let config = load_config_with_rules(None, None);
                match config.gui.resolved_close_action() {
                    "tray" => {
                        let _ = window.hide();
                        api.prevent_close();
                    }
                    "taskbar" => {
                        let _ = window.minimize();
                        api.prevent_close();
                    }
                    _ => {
                        // "close" -> comportamiento nativo del SO, no prevenimos el cierre
                    }
                }
            }
            tauri::WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => {
                let config = load_config_with_rules(None, None);
                if config.gui.minimize_to_tray {
                    let _ = window.hide();
                }
            }
            _ => {}
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            inspect_and_decode_encoded,
            obfuscate_content,
            deobfuscate_content,
            scan_content,
            scan_file_command,
            scan_directory_command,
            cancel_scan_command,
            get_scan_progress,
            get_default_vault_info,
            inspect_vault_file,
            read_vault_file,
            save_vault_file,
            list_all_vaults,
            create_vault_file,
            rename_vault_file,
            delete_vault_file,
            export_vault_file,
            import_vault_file,
            restore_vault_backup_file,
            has_vault_backup_file,
            change_vault_password_file,
            set_window_title,
            create_backup_file,
            restore_backup_file,
            update_mapping_pair,
            batch_update_mapping_pairs,
            update_tray_labels,
            delete_mapping_pairs,
            get_system_clipboard,
            set_system_clipboard,
            clear_system_clipboard,
            get_app_settings,
            save_app_settings,
            get_ignored_domains,
            save_ignored_domains,
            process_file_command,
            save_plain_decoded_file,
            save_plain_decoded_text,
            reset_config_command,
            get_debug_mode,
            set_debug_mode_command,
            get_debug_logs,
            clear_debug_logs,
            clear_scan_cache_command,
            check_pandoc_available,
            is_directory,
            get_detector_learning,
            record_detector_feedback,
            export_detector_learning,
            clear_detector_learning
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
