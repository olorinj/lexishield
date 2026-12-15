//! Adaptador de logs estructurados y semiestructurados (KVP, Logfmt, Syslog, CSV).
//!
//! Respeta cabeceras, nombres de campo (pares clave=valor tipo `src_ip=...`) y
//! marcas de tiempo de syslog, anonimizando exclusivamente los valores sensibles.

use crate::engine::replacer::CompiledReplacer;
use crate::models::ObfuscationError;
use regex::Regex;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;

static KVP_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([a-zA-Z0-9_\-\.]+)=((?:"[^"]*")|(?:[^\";\s\]]+))"#).expect("Regex KVP inválida")
});

#[derive(Default)]
pub struct LogAdapter;

impl LogAdapter {
    pub fn new() -> Self {
        Self
    }

    /// Comprueba si el texto tiene formato típico de líneas de log estructuradas o KVP.
    pub fn is_log_format(text: &str) -> bool {
        let lines: Vec<&str> = text.lines().take(10).collect();
        if lines.is_empty() {
            return false;
        }

        let kvp_count = lines
            .iter()
            .filter(|l| KVP_REGEX.is_match(l) || l.contains(" - - [") || l.contains("]: "))
            .count();

        kvp_count > 0
    }

    /// Procesa el log línea a línea respetando nombres de campos y delimitadores.
    pub fn process_log(
        &self,
        text: &str,
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
    ) -> Result<(String, usize), ObfuscationError> {
        self.process_log_with_substring_keys(
            text,
            replacement_map,
            strict_word_boundaries,
            &std::collections::HashSet::new(),
        )
    }

    /// Variante de `process_log` que permite omitir límites de palabra para claves específicas.
    pub fn process_log_with_substring_keys(
        &self,
        text: &str,
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
        substring_keys: &std::collections::HashSet<String>,
    ) -> Result<(String, usize), ObfuscationError> {
        if text.is_empty() || replacement_map.is_empty() {
            return Ok((text.to_string(), 0));
        }

        let replacer = CompiledReplacer::new_with_substring_keys(
            replacement_map,
            strict_word_boundaries,
            substring_keys,
        );
        self.process_log_with_replacer(text, &replacer)
    }

    /// Procesa logs reutilizando un `CompiledReplacer` precompilado.
    pub fn process_log_with_replacer(
        &self,
        text: &str,
        replacer: &CompiledReplacer,
    ) -> Result<(String, usize), ObfuscationError> {
        if text.is_empty() || replacer.is_empty() {
            return Ok((text.to_string(), 0));
        }
        let mut total_replacements = 0;
        let mut output_lines = Vec::new();

        for line in text.lines() {
            if line.trim().is_empty() {
                output_lines.push(String::new());
                continue;
            }

            // Si la línea contiene pares clave=valor, procesar segmentos KVP y texto intercalado
            if KVP_REGEX.is_match(line) {
                let mut line_res = String::with_capacity(line.len());
                let mut last_idx = 0;

                for caps in KVP_REGEX.captures_iter(line) {
                    let full_match = caps.get(0).unwrap();
                    let match_start = full_match.start();
                    let match_end = full_match.end();

                    // Procesar texto libre antes del par KVP
                    if match_start > last_idx {
                        let prefix = &line[last_idx..match_start];
                        let (new_prefix, count) = replacer.replace(prefix);
                        total_replacements += count;
                        line_res.push_str(&new_prefix);
                    }

                    let key = &caps[1];
                    let val = &caps[2];

                    let is_quoted = val.starts_with('"') && val.ends_with('"');
                    let raw_val = if is_quoted && val.len() >= 2 {
                        &val[1..val.len() - 1]
                    } else {
                        val
                    };

                    let (new_val, count) = replacer.replace(raw_val);
                    total_replacements += count;

                    if is_quoted {
                        let _ = write!(line_res, "{key}=\"{new_val}\"");
                    } else {
                        let _ = write!(line_res, "{key}={new_val}");
                    }

                    last_idx = match_end;
                }

                // Procesar texto libre posterior al último par KVP
                if last_idx < line.len() {
                    let suffix = &line[last_idx..];
                    let (new_suffix, count) = replacer.replace(suffix);
                    total_replacements += count;
                    line_res.push_str(&new_suffix);
                }

                output_lines.push(line_res);
            } else {
                // Línea de log estándar: aplicar reemplazo con guardia de palabras
                let (replaced_line, count) = replacer.replace(line);
                total_replacements += count;
                output_lines.push(replaced_line);
            }
        }

        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut final_output = output_lines.join(eol);
        if text.ends_with(eol) {
            final_output.push_str(eol);
        } else if text.ends_with('\n') {
            final_output.push('\n');
        }
        Ok((final_output, total_replacements))
    }
}
