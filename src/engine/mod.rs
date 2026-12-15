//! Motor principal de ofuscación y desofuscación de LexiShield.

pub mod mapping_manager;
pub mod replacer;

use crate::config::LexiConfig;
use crate::detectors::DetectorRegistry;
use crate::encoded_content::{
    EncodedPayloadMode, extract_decoded_views_for_scan, inspect_and_expand_encoded,
    process_reencoded_payloads,
};
use crate::format_adapters::FormatOrchestrator;
use crate::models::{FormatType, Mapping, ObfuscationError, ObfuscationReport};
use crate::validator::SyntaxValidator;
pub use mapping_manager::MappingManager;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;
use std::time::Instant;

/// Motor central de LexiShield.
pub struct ObfuscatorEngine {
    pub config: LexiConfig,
    pub manager: MappingManager,
    pub detectors: DetectorRegistry,
    pub format_orchestrator: FormatOrchestrator,
}

impl ObfuscatorEngine {
    pub fn new(config: LexiConfig) -> Self {
        let detectors = DetectorRegistry::with_full_options(
            &config.custom_rules,
            &config.ignore.ignored_domains,
            config.ignore.ignore_netmasks,
            &config.contextual_keys,
        );
        Self {
            config,
            manager: MappingManager::new(),
            detectors,
            format_orchestrator: FormatOrchestrator::new(),
        }
    }

    /// Escanea el contenido y registra automáticamente los mapeos en el gestor.
    pub fn scan_and_register_mappings(
        &mut self,
        content: &str,
    ) -> Result<Vec<Mapping>, ObfuscationError> {
        self.scan_and_register_mappings_with_cb(content, None)
    }

    pub fn scan_and_register_mappings_with_cb(
        &mut self,
        content: &str,
        mut on_found: Option<&mut dyn FnMut(&Mapping)>,
    ) -> Result<Vec<Mapping>, ObfuscationError> {
        let mut newly_added = self.scan_single_view_with_cb(
            content,
            match &mut on_found {
                Some(f) => Some(&mut **f),
                None => None,
            },
        )?;

        if self.config.general.encoded_payload_mode != EncodedPayloadMode::Off {
            let decoded_views = extract_decoded_views_for_scan(content);
            for view in &decoded_views {
                let extra = self.scan_single_view_with_cb(
                    view,
                    match &mut on_found {
                        Some(f) => Some(&mut **f),
                        None => None,
                    },
                )?;
                newly_added.extend(extra);
            }
        }

        Ok(newly_added)
    }

    fn scan_single_view_with_cb(
        &mut self,
        content: &str,
        mut on_found: Option<&mut dyn FnMut(&Mapping)>,
    ) -> Result<Vec<Mapping>, ObfuscationError> {
        let mut contextual_mappings = Vec::new();

        // Si el contenido es JSON válido, extraer primero los mapeos guiados por clave/ruta en una sola pasada
        let json_stream =
            crate::format_adapters::json_adapter::JsonAdapter::parse_json_stream(content);
        for json_val in &json_stream {
            let extracted = self.format_orchestrator.json.extract_contextual_mappings(
                json_val,
                &self.detectors.hostname,
                &self.detectors.sid,
                &self.detectors.domain,
            );
            for m in extracted {
                if let Some(ref mut cb) = on_found {
                    cb(&m);
                }
                contextual_mappings.push(m);
            }
        }

        // Extraer mapeos contextuales en logs (KVP/Logfmt/CEF), XML y YAML (ej. user="DATOS")
        for m in self.detectors.contextual_kv.extract_mappings(content) {
            if self.manager.contains_original(&m.original)
                || self.manager.has_pseudonym(&m.original)
                || (MappingManager::is_case_insensitive_detector(&m.detector_type, &m.original)
                    && self
                        .manager
                        .get_mapping_case_insensitive(&m.original)
                        .is_some())
            {
                continue;
            }
            if let Some(ref mut cb) = on_found {
                cb(&m);
            }
            contextual_mappings.push(m);
        }

        // Registrar automáticamente el nombre de usuario local del sistema si aparece en el contenido
        if let Some(sys_user) = crate::config::get_system_username()
            && content.contains(&sys_user)
            && !self.manager.contains_original(&sys_user)
        {
            let pseudo = format!("user_{:04x}", rand::random::<u16>());
            let user_mapping = Mapping::new(
                &sys_user,
                &pseudo,
                crate::models::DetectorType::Custom("Username".to_string()),
            );
            if let Some(ref mut cb) = on_found {
                cb(&user_mapping);
            }
            contextual_mappings.push(user_mapping);
        }

        // Cargar mapeos contextuales en el manager primero para que sirvan de salvaguarda o prioridad
        let mut newly_added = Vec::new();
        if !contextual_mappings.is_empty() {
            newly_added = self.manager.load_mappings(contextual_mappings)?;
        }

        // Recopilar tokens activos (originales y pseudónimos) ya presentes en la bóveda
        // para habilitar ofuscación parcial inteligente en rutas de disco y URLs.
        let mut known_tokens: std::collections::HashSet<String> = std::collections::HashSet::new();
        for m in self.manager.get_mappings() {
            if !m.omitted && m.pseudonym != "=" {
                if m.original.len() >= 3 {
                    known_tokens.insert(m.original);
                }
                if m.pseudonym.len() >= 3 {
                    known_tokens.insert(m.pseudonym);
                }
            }
        }

        let mut detected = self.detectors.scan_text_with_known_tokens(
            content,
            &self.config.detector_priority_order,
            self.config.min_token_length(),
            &known_tokens,
            match &mut on_found {
                Some(f) => Some(&mut **f),
                None => None,
            },
        );

        // Evitar doble ofuscación si un fragmento detectado ya es un pseudónimo activo de la bóveda
        // y unificar variantes de mayúsculas/minúsculas de identificadores elegibles bajo un único mapeo canónico.
        let mut seen_ci_batch: std::collections::HashSet<String> = std::collections::HashSet::new();
        detected.retain(|m| {
            if self.manager.has_pseudonym(&m.original) {
                return false;
            }
            if MappingManager::is_case_insensitive_detector(&m.detector_type, &m.original) {
                if self.manager.get_mapping(&m.original).is_none()
                    && self
                        .manager
                        .get_mapping_case_insensitive(&m.original)
                        .is_some()
                {
                    return false;
                }
                if !seen_ci_batch.insert(m.original.to_ascii_lowercase()) {
                    return false;
                }
            }
            true
        });

        // Garantizar que ningún seudónimo colisione con mapeos previamente registrados en el manager
        for m in &mut detected {
            if let Some(existing) = self.manager.get_mapping(&m.original) {
                m.pseudonym = existing.pseudonym.clone();
                m.omitted = existing.omitted;
                continue;
            }
            if m.detector_type == crate::models::DetectorType::DomainFqdn
                && let Some((orig_ip, suffix)) =
                    crate::detectors::network::DomainDetector::extract_rima_ptr_ip(&m.original)
                && let Some(existing_ip) = self.manager.get_mapping(&orig_ip)
                && let Some(reconstructed) =
                    crate::detectors::network::DomainDetector::reconstruct_rima_ptr(
                        &existing_ip.pseudonym,
                        &suffix,
                    )
            {
                m.pseudonym = reconstructed;
                continue;
            }
            let mut attempts = 0;
            while self.manager.has_pseudonym(&m.pseudonym) && attempts < 1000 {
                m.pseudonym = self
                    .detectors
                    .generate_pseudonym_for(&m.original, &m.detector_type);
                attempts += 1;
            }
        }

        let more_added = self.manager.load_mappings(detected)?;
        newly_added.extend(more_added);
        Ok(newly_added)
    }

    /// Limpia las cachés y estados de sesión del motor de ofuscación.
    pub fn clean_cache(&mut self) {
        self.manager.clear();
        let mut scan_cache = crate::cache::ScanCache::load();
        let _ = scan_cache.clear();
        log::debug!("Caché y tabla de mapeos de sesión del motor limpiadas.");
    }

    /// Añade un mapeo manual asegurando inyectividad.
    pub fn add_mapping(&mut self, mapping: Mapping) -> Result<(), ObfuscationError> {
        self.manager.add_mapping(mapping)
    }

    /// Aplica la ofuscación completa (Original -> Seudónimo) sobre el texto.
    pub fn obfuscate_text(
        &self,
        text: &str,
        format: FormatType,
    ) -> Result<(String, ObfuscationReport), ObfuscationError> {
        self.transform_text(text, format, false)
    }

    /// Aplica la desofuscación completa (Seudónimo -> Original) sobre el texto.
    pub fn deobfuscate_text(
        &self,
        text: &str,
        format: FormatType,
    ) -> Result<(String, ObfuscationReport), ObfuscationError> {
        self.transform_text(text, format, true)
    }

    fn transform_text(
        &self,
        text: &str,
        format: FormatType,
        reverse: bool,
    ) -> Result<(String, ObfuscationReport), ObfuscationError> {
        let start_time = Instant::now();
        let original_len = text.len();

        let replacement_map = self.manager.get_replacement_map(reverse);
        let substring_keys = self.manager.get_substring_keys(reverse);
        let case_insensitive_keys = self.manager.get_case_insensitive_keys(reverse);
        let strict_wb = self.config.strict_word_boundaries();

        let mut encoded_blocks_processed = 0usize;
        let effective_source;
        let source_for_validation: &str;

        let (mut result_text, mut replacements_count, detected_format) =
            match self.config.general.encoded_payload_mode {
                EncodedPayloadMode::ExpandClear => {
                    let inspected = inspect_and_expand_encoded(text);
                    encoded_blocks_processed = inspected.blocks_decoded;
                    effective_source = if self.config.general.merge_encoded_chunks {
                        inspected
                            .merged_chunks_text
                            .unwrap_or(inspected.expanded_text)
                    } else {
                        inspected.expanded_text
                    };
                    source_for_validation = &effective_source;
                    self.format_orchestrator.process_content_with_options(
                        &effective_source,
                        format,
                        &replacement_map,
                        strict_wb,
                        &substring_keys,
                        &case_insensitive_keys,
                    )?
                }
                EncodedPayloadMode::Off | EncodedPayloadMode::Reencode => {
                    source_for_validation = text;
                    self.format_orchestrator.process_content_with_options(
                        text,
                        format,
                        &replacement_map,
                        strict_wb,
                        &substring_keys,
                        &case_insensitive_keys,
                    )?
                }
            };

        if self.config.general.encoded_payload_mode == EncodedPayloadMode::Reencode
            && !replacement_map.is_empty()
        {
            let precompiled_replacer = crate::engine::replacer::CompiledReplacer::new_with_options(
                &replacement_map,
                strict_wb,
                &substring_keys,
                &case_insensitive_keys,
            );
            let (reencoded_out, inner_repl, enc_blocks) =
                process_reencoded_payloads(&result_text, reverse, |decoded_chunk| {
                    if crate::format_adapters::json_adapter::JsonAdapter::is_valid_json(
                        decoded_chunk,
                    ) || crate::format_adapters::xml_adapter::XmlAdapter::is_valid_xml(
                        decoded_chunk,
                    ) {
                        self.format_orchestrator
                            .process_content_with_options(
                                decoded_chunk,
                                FormatType::Auto,
                                &replacement_map,
                                strict_wb,
                                &substring_keys,
                                &case_insensitive_keys,
                            )
                            .map_or_else(|_| (decoded_chunk.to_string(), 0), |(s, c, _)| (s, c))
                    } else {
                        precompiled_replacer.replace(decoded_chunk)
                    }
                });
            result_text = reencoded_out;
            replacements_count += inner_repl;
            encoded_blocks_processed = enc_blocks;
        }

        let mut warnings = Vec::new();
        let mut syntax_valid = true;
        let mut schema_intact = true;

        if self.config.validate_syntax_post_process() {
            match SyntaxValidator::validate(source_for_validation, &result_text, detected_format) {
                Ok(vreport) => {
                    syntax_valid = vreport.syntax_valid;
                    schema_intact = vreport.schema_keys_intact;
                    warnings.extend(vreport.issues);
                }
                Err(e) => {
                    warnings.push(format!("Aviso de validación: {e}"));
                    schema_intact = false;
                }
            }
        }

        let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;
        let report = ObfuscationReport {
            format_detected: detected_format,
            original_length: original_len,
            result_length: result_text.len(),
            replacements_applied: replacements_count,
            encoded_blocks_processed,
            elapsed_ms,
            schema_intact,
            syntax_valid,
            warnings,
        };

        log::info!(
            "Transformación completada en {elapsed_ms:.2}ms [Formato: {detected_format:?}, Reemplazos: {replacements_count}]"
        );

        Ok((result_text, report))
    }

    /// Escanea un archivo en disco (de texto u Office OpenXML) y registra automáticamente sus entidades.
    pub fn scan_file_with_cb(
        &mut self,
        path: &Path,
        mut on_found: Option<&mut dyn FnMut(&Mapping)>,
    ) -> Result<Vec<Mapping>, ObfuscationError> {
        let mut file = std::fs::File::open(path)?;

        // Comprobar cabecera mágica (ZIP) para delegar a OfficeAdapter si es necesario
        let mut magic_buf = [0u8; 4];
        if file.read_exact(&mut magic_buf).is_ok() && &magic_buf == b"PK\x03\x04" {
            // Leer completo y comprobar si es office
            let bytes = fs::read(path)?;
            if crate::format_adapters::office_adapter::OfficeAdapter::detect_office_type(&bytes)
                != crate::format_adapters::office_adapter::OfficeType::Unknown
            {
                let extracted_text = self.format_orchestrator.office.extract_text(&bytes)?;
                return self.scan_and_register_mappings_with_cb(
                    &extracted_text,
                    match &mut on_found {
                        Some(f) => Some(&mut **f),
                        None => None,
                    },
                );
            }
        }

        // Para archivos de texto de hasta 16 MB, analizar en bloque para detectar columnas CSV codificadas y fragmentos multiparte
        if let Ok(meta) = file.metadata()
            && meta.len() <= 16 * 1024 * 1024
        {
            file.seek(std::io::SeekFrom::Start(0))?;
            let mut full_bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
            if file.read_to_end(&mut full_bytes).is_ok()
                && let Ok(full_text) = String::from_utf8(full_bytes)
            {
                return self.scan_and_register_mappings_with_cb(&full_text, on_found);
            }
        }

        // Resetear puntero y analizar línea por línea (Alta eficiencia O(1) memoria, al igual que el CLI)
        file.seek(std::io::SeekFrom::Start(0))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut byte_buf = Vec::new();
        let mut all_mappings = Vec::new();

        loop {
            byte_buf.clear();
            let n = reader.read_until(b'\n', &mut byte_buf)?;
            if n == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&byte_buf);
            let mut file_new = self.scan_and_register_mappings_with_cb(
                &line,
                match &mut on_found {
                    Some(f) => Some(&mut **f),
                    None => None,
                },
            )?;
            all_mappings.append(&mut file_new);
        }

        Ok(all_mappings)
    }

    pub fn scan_file(&mut self, path: &Path) -> Result<Vec<Mapping>, ObfuscationError> {
        self.scan_file_with_cb(path, None)
    }

    /// Procesa un archivo en disco de forma segura (detectando automáticamente texto plano vs Office OpenXML).
    pub fn process_file(
        &self,
        input_path: &Path,
        output_path: &Path,
        format: FormatType,
        reverse: bool,
    ) -> Result<ObfuscationReport, ObfuscationError> {
        let bytes = fs::read(input_path)?;
        let office_type =
            crate::format_adapters::office_adapter::OfficeAdapter::detect_office_type(&bytes);

        if office_type == crate::format_adapters::office_adapter::OfficeType::Unknown {
            let content = String::from_utf8(bytes).map_err(|e| {
                ObfuscationError::InvalidFormat(format!(
                    "El archivo no contiene texto UTF-8 válido: {e}"
                ))
            })?;
            let (transformed, report) = self.transform_text(&content, format, reverse)?;
            fs::write(output_path, transformed)?;
            Ok(report)
        } else {
            let start_time = Instant::now();
            let original_len = bytes.len();
            let replacement_map = self.manager.get_replacement_map(reverse);
            let substring_keys = self.manager.get_substring_keys(reverse);
            let case_insensitive_keys = self.manager.get_case_insensitive_keys(reverse);
            let office_replacer = crate::engine::replacer::CompiledReplacer::new_with_options(
                &replacement_map,
                self.config.strict_word_boundaries(),
                &substring_keys,
                &case_insensitive_keys,
            );

            let (output_bytes, count, _) = self
                .format_orchestrator
                .office
                .process_office_with_replacer(&bytes, &office_replacer)?;

            fs::write(output_path, &output_bytes)?;
            let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;

            Ok(ObfuscationReport {
                format_detected: FormatType::Xml,
                original_length: original_len,
                result_length: output_bytes.len(),
                replacements_applied: count,
                encoded_blocks_processed: 0,
                elapsed_ms,
                schema_intact: true,
                syntax_valid: true,
                warnings: Vec::new(),
            })
        }
    }
}
