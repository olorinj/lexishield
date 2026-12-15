//! Motor de reemplazo de subcadenas en una sola pasada de alto rendimiento (Aho-Corasick Token Replacer).

use aho_corasick::{AhoCorasick, MatchKind};
use std::collections::{HashMap, HashSet};

/// Estructura de reemplazo de tokens precompilada con el autómata Aho-Corasick.
///
/// Ofrece complejidad de búsqueda y reemplazo estrictamente lineal O(N) sin retroceso
/// ni compilación de expresiones regulares pesadas.
#[derive(Debug, Clone)]
pub struct CompiledReplacer {
    automa: Option<AhoCorasick>,
    replacements: Vec<String>,
    strict_word_boundaries: bool,
    pattern_lengths: Vec<usize>,
    skip_word_boundary: Vec<bool>,
    automa_ci: Option<AhoCorasick>,
    replacements_ci: Vec<String>,
    pattern_lengths_ci: Vec<usize>,
    skip_word_boundary_ci: Vec<bool>,
}

impl CompiledReplacer {
    /// Construye una nueva instancia precompilada ordenando términos por longitud descendente
    /// y configurando coincidencia LeftmostLongest para dar precedencia a patrones específicos.
    pub fn new(replacement_map: &HashMap<String, String>, strict_word_boundaries: bool) -> Self {
        Self::new_with_options(
            replacement_map,
            strict_word_boundaries,
            &HashSet::new(),
            &HashSet::new(),
        )
    }

    /// Construye una instancia precompilada permitiendo omitir la comprobación de límites de palabra
    /// para un conjunto específico de claves (p. ej. pares manuales/Custom de longitud >= 3).
    pub fn new_with_substring_keys(
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
        substring_keys: &HashSet<String>,
    ) -> Self {
        Self::new_with_options(
            replacement_map,
            strict_word_boundaries,
            substring_keys,
            &HashSet::new(),
        )
    }

    /// Construye una instancia precompilada con soporte simultáneo para:
    /// - Coincidencias exactas (*case-sensitive*, prioridad máxima).
    /// - Claves sin límites estrictos de palabra (`substring_keys`).
    /// - Coincidencias *case-insensitive* en los huecos no capturados (`case_insensitive_keys`).
    pub fn new_with_options(
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
        substring_keys: &HashSet<String>,
        case_insensitive_keys: &HashSet<String>,
    ) -> Self {
        if replacement_map.is_empty() {
            return Self {
                automa: None,
                replacements: Vec::new(),
                strict_word_boundaries,
                pattern_lengths: Vec::new(),
                skip_word_boundary: Vec::new(),
                automa_ci: None,
                replacements_ci: Vec::new(),
                pattern_lengths_ci: Vec::new(),
                skip_word_boundary_ci: Vec::new(),
            };
        }

        // Ordenar términos por longitud descendente para que LeftmostLongest
        // y la prioridad de patrones mantengan precedencia idéntica a la especificación.
        let mut entries: Vec<(&String, &String)> = replacement_map.iter().collect();
        entries.sort_by_key(|(orig, _)| std::cmp::Reverse(orig.len()));

        let mut patterns = Vec::with_capacity(entries.len());
        let mut replacements = Vec::with_capacity(entries.len());
        let mut pattern_lengths = Vec::with_capacity(entries.len());
        let mut skip_word_boundary = Vec::with_capacity(entries.len());

        let mut patterns_ci = Vec::new();
        let mut replacements_ci = Vec::new();
        let mut pattern_lengths_ci = Vec::new();
        let mut skip_word_boundary_ci = Vec::new();

        for (orig, repl) in entries {
            let skip_wb = substring_keys.contains(orig.as_str());
            patterns.push(orig.as_str());
            replacements.push(repl.clone());
            pattern_lengths.push(orig.len());
            skip_word_boundary.push(skip_wb);

            if case_insensitive_keys.contains(orig.as_str()) {
                patterns_ci.push(orig.as_str());
                replacements_ci.push(repl.clone());
                pattern_lengths_ci.push(orig.len());
                skip_word_boundary_ci.push(skip_wb);
            }
        }

        let automa = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(&patterns)
            .ok();

        let automa_ci = if patterns_ci.is_empty() {
            None
        } else {
            AhoCorasick::builder()
                .match_kind(MatchKind::LeftmostLongest)
                .ascii_case_insensitive(true)
                .build(&patterns_ci)
                .ok()
        };

        Self {
            automa,
            replacements,
            strict_word_boundaries,
            pattern_lengths,
            skip_word_boundary,
            automa_ci,
            replacements_ci,
            pattern_lengths_ci,
            skip_word_boundary_ci,
        }
    }

    /// Comprueba si los límites del término son delimitadores de palabra (\b)
    #[inline]
    fn is_word_boundary(bytes: &[u8], start: usize, end: usize) -> bool {
        let is_prev_word_char = if start > 0 {
            let prev = bytes[start - 1];
            prev.is_ascii_alphanumeric() || prev == b'_'
        } else {
            false
        };

        let is_first_word_char = if start < bytes.len() {
            let cur = bytes[start];
            cur.is_ascii_alphanumeric() || cur == b'_'
        } else {
            false
        };

        if is_prev_word_char && is_first_word_char {
            return false;
        }

        let is_last_word_char = if end > 0 && end <= bytes.len() {
            let cur = bytes[end - 1];
            cur.is_ascii_alphanumeric() || cur == b'_'
        } else {
            false
        };

        let is_next_word_char = if end < bytes.len() {
            let next = bytes[end];
            next.is_ascii_alphanumeric() || next == b'_'
        } else {
            false
        };

        !(is_last_word_char && is_next_word_char)
    }

    /// Ejecuta el reemplazo de tokens sobre el texto proporcionado sin clonaciones intermedias redundantes.
    pub fn replace(&self, text: &str) -> (String, usize) {
        if text.is_empty() {
            return (String::new(), 0);
        }

        let Some(ref automa) = self.automa else {
            return (text.to_string(), 0);
        };

        let text_bytes = text.as_bytes();
        let mut result = String::with_capacity(text.len());
        let mut replacements_count = 0;
        let mut last_end = 0;

        for m in automa.find_iter(text) {
            let start = m.start();
            let end = m.end();

            // Si se requiere word boundaries estrictos, comprobar los límites del match
            // salvo que el patrón esté marcado para sustitución como subcadena.
            let pat_idx = m.pattern().as_usize();
            let skip_boundary = self
                .skip_word_boundary
                .get(pat_idx)
                .copied()
                .unwrap_or(false);
            if self.strict_word_boundaries && !skip_boundary {
                let pat_len = self.pattern_lengths.get(pat_idx).copied().unwrap_or(0);
                if pat_len > 0 && !Self::is_word_boundary(text_bytes, start, end) {
                    continue;
                }
            }

            // Añadir texto no coincidente previo (aplicando fallback case-insensitive si está activo)
            if start > last_end {
                self.push_gap_with_ci(
                    text,
                    text_bytes,
                    last_end,
                    start,
                    &mut result,
                    &mut replacements_count,
                );
            }

            // Añadir el reemplazo directamente
            if let Some(replacement) = self.replacements.get(m.pattern().as_usize()) {
                result.push_str(replacement);
                replacements_count += 1;
            } else {
                result.push_str(&text[start..end]);
            }

            last_end = end;
        }

        if last_end < text.len() {
            self.push_gap_with_ci(
                text,
                text_bytes,
                last_end,
                text.len(),
                &mut result,
                &mut replacements_count,
            );
        }

        (result, replacements_count)
    }

    /// Aplica el autómata *case-insensitive* sobre un hueco `[gap_start..gap_end]` no cubierto
    /// por coincidencias exactas, validando límites de palabra contra el búfer completo `text_bytes`.
    fn push_gap_with_ci(
        &self,
        full_text: &str,
        full_bytes: &[u8],
        gap_start: usize,
        gap_end: usize,
        out: &mut String,
        replacements_count: &mut usize,
    ) {
        let gap = &full_text[gap_start..gap_end];
        let Some(ref automa_ci) = self.automa_ci else {
            out.push_str(gap);
            return;
        };

        let mut cursor = 0;
        for m in automa_ci.find_iter(gap) {
            let abs_start = gap_start + m.start();
            let abs_end = gap_start + m.end();
            let pat_idx = m.pattern().as_usize();
            let skip_boundary = self
                .skip_word_boundary_ci
                .get(pat_idx)
                .copied()
                .unwrap_or(false);
            if self.strict_word_boundaries && !skip_boundary {
                let pat_len = self.pattern_lengths_ci.get(pat_idx).copied().unwrap_or(0);
                if pat_len > 0 && !Self::is_word_boundary(full_bytes, abs_start, abs_end) {
                    continue;
                }
            }

            if m.start() > cursor {
                out.push_str(&gap[cursor..m.start()]);
            }
            if let Some(replacement) = self.replacements_ci.get(pat_idx) {
                out.push_str(replacement);
                *replacements_count += 1;
            } else {
                out.push_str(&gap[m.start()..m.end()]);
            }
            cursor = m.end();
        }

        if cursor < gap.len() {
            out.push_str(&gap[cursor..]);
        }
    }

    /// Comprueba si hay patrones compilados activos para sustitución.
    pub fn is_empty(&self) -> bool {
        self.automa.is_none() || self.replacements.is_empty()
    }
}

/// Realiza reemplazos en una sola pasada evitando el efecto cascada (A -> B, B -> C).
///
/// Ordena los términos de búsqueda por longitud descendente para que los patrones
/// más largos tengan precedencia sobre subcadenas parciales más cortas.
pub fn apply_single_pass_replacements(
    text: &str,
    replacement_map: &HashMap<String, String>,
    strict_word_boundaries: bool,
) -> (String, usize) {
    let replacer = CompiledReplacer::new(replacement_map, strict_word_boundaries);
    replacer.replace(text)
}

/// Variante de `apply_single_pass_replacements` que permite omitir límites de palabra
/// para un conjunto específico de claves (p. ej. pares Custom/manuales >= 3 caracteres).
pub fn apply_single_pass_replacements_with_substring_keys(
    text: &str,
    replacement_map: &HashMap<String, String>,
    strict_word_boundaries: bool,
    substring_keys: &HashSet<String>,
) -> (String, usize) {
    let replacer = CompiledReplacer::new_with_substring_keys(
        replacement_map,
        strict_word_boundaries,
        substring_keys,
    );
    replacer.replace(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_substring_keys_bypass_word_boundaries() {
        let mut map = HashMap::new();
        map.insert("ALFA".to_string(), "OMEGA".to_string());
        map.insert("192.168.1.1".to_string(), "10.0.0.1".to_string());

        let mut substring_keys = HashSet::new();
        substring_keys.insert("ALFA".to_string());

        let input = "Servidor SRV-ALFA01 y ALFAWEB, pero 192.168.1.10 y alfa no cambian.";
        let (out, count) =
            apply_single_pass_replacements_with_substring_keys(input, &map, true, &substring_keys);

        assert_eq!(count, 2);
        assert_eq!(
            out,
            "Servidor SRV-OMEGA01 y OMEGAWEB, pero 192.168.1.10 y alfa no cambian."
        );
    }
}
