//! Adaptador estructurado para JSON con consciencia semántica y perfil Wazuh/SIEM.
//!
//! Garantiza que SOLO los valores de las cadenas sean ofuscados, manteniendo intactas
//! todas las claves (keys), tipos numéricos, booleanos, nulos y estructura de objetos/arrays.
//! Además, implementa reglas contextuales por clave/ruta para logs de seguridad SIEM (Wazuh).

use crate::detectors::network::{DomainDetector, HostnameDetector};
use crate::detectors::windows::WindowsSidDetector;
use crate::engine::replacer::CompiledReplacer;
use crate::models::{DetectorType, Mapping, ObfuscationError};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default)]
pub struct JsonAdapter;

impl JsonAdapter {
    pub fn new() -> Self {
        Self
    }

    /// Parsea una cadena JSON que puede contener un único objeto, un array o un flujo de múltiples objetos (NDJSON / JSON Lines).
    pub fn parse_json_stream(text: &str) -> Vec<Value> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<Value>();
        let mut results = Vec::new();
        for item in stream {
            match item {
                Ok(v) => results.push(v),
                Err(_) => return Vec::new(),
            }
        }
        results
    }

    /// Comprueba si el texto de entrada es un JSON o un flujo de múltiples alertas JSON (NDJSON) sintácticamente válido.
    pub fn is_valid_json(text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        if ((trimmed.starts_with('{') && trimmed.ends_with('}'))
            || (trimmed.starts_with('[') && trimmed.ends_with(']')))
            && serde_json::from_str::<Value>(trimmed).is_ok()
        {
            return true;
        }
        // Comprobar si es un flujo de múltiples objetos JSON (NDJSON / stream)
        let stream = Self::parse_json_stream(trimmed);
        !stream.is_empty()
    }

    /// Detecta si el JSON corresponde a una alerta o evento de Wazuh/SIEM.
    pub fn is_wazuh_format(value: &Value) -> bool {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(idx)) = map.get("_index")
                    && (idx.starts_with("wazuh-alerts") || idx.starts_with("wazuh-archives"))
                {
                    return true;
                }
                if map.contains_key("agent") && map.contains_key("manager") {
                    return true;
                }
                if let Some(Value::Object(data)) = map.get("data")
                    && (data.contains_key("win") || data.contains_key("vulnerability"))
                {
                    return true;
                }
                false
            }
            Value::Array(arr) => arr.first().is_some_and(Self::is_wazuh_format),
            _ => false,
        }
    }

    /// Comprueba si una cadena representa un literal hexadecimal (ej: "0x80000000000000", "0x2aeea762").
    pub fn is_hex_literal(val: &str) -> bool {
        let s = val.trim();
        if let Some(rest) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit())
        } else {
            false
        }
    }

    /// Comprueba si la ruta de claves pertenece al contexto de eventos de sistema o seguridad (SIEM, Windows EventLog, Wazuh, Sysmon).
    pub fn is_security_event_path(path: &[String]) -> bool {
        const SECURITY_SEGMENTS: &[&str] = &[
            "eventdata",
            "event_data",
            "win",
            "system",
            "security",
            "audit",
            "wazuh",
            "agent",
            "manager",
            "sysmon",
            "winlog",
            "data",
        ];
        path.iter().any(|segment| {
            SECURITY_SEGMENTS
                .iter()
                .any(|s| segment.eq_ignore_ascii_case(s))
        })
    }

    /// Comprueba si una clave JSON está protegida en cualquier contexto.
    pub fn is_ignored_key(key: &str) -> bool {
        const IGNORED_KEYS: &[&str] = &[
            "keywords",
            "targetlogonid",
            "subjectlogonid",
            "logonid",
            "eventid",
            "processid",
            "threadid",
            "opcode",
            "level",
            "task",
            "version",
            "id",
        ];
        IGNORED_KEYS.iter().any(|k| key.eq_ignore_ascii_case(k))
    }

    /// Comprueba si una ruta y su valor representan un campo técnico protegido en logs de seguridad.
    ///
    /// Evita falsos positivos en JSONs de negocio (ej. `{"keywords": "CEO secreto"}` NO se ignora,
    /// pero `{"eventdata": {"keywords": "0x80000000000000"}}` SÍ se ignora).
    pub fn is_protected_json_path(path: &[String], value_str: &str) -> bool {
        let current_key = path.last().map_or("", String::as_str);
        if current_key.is_empty() {
            return false;
        }

        if current_key.eq_ignore_ascii_case("keywords")
            || current_key.eq_ignore_ascii_case("targetlogonid")
            || current_key.eq_ignore_ascii_case("subjectlogonid")
            || current_key.eq_ignore_ascii_case("logonid")
        {
            return Self::is_security_event_path(path) || Self::is_hex_literal(value_str);
        }

        if current_key.eq_ignore_ascii_case("eventid")
            || current_key.eq_ignore_ascii_case("processid")
            || current_key.eq_ignore_ascii_case("threadid")
            || current_key.eq_ignore_ascii_case("opcode")
            || current_key.eq_ignore_ascii_case("level")
            || current_key.eq_ignore_ascii_case("task")
            || current_key.eq_ignore_ascii_case("version")
        {
            return Self::is_security_event_path(path)
                || Self::is_hex_literal(value_str)
                || value_str.bytes().all(|b| b.is_ascii_digit());
        }

        false
    }

    /// Extrae entidades estructuradas y respetando el perfil semántico de Wazuh/SIEM.
    pub fn extract_contextual_mappings(
        &self,
        value: &Value,
        hostname_detector: &HostnameDetector,
        sid_detector: &WindowsSidDetector,
        domain_detector: &DomainDetector,
    ) -> Vec<Mapping> {
        let mut mappings = Vec::new();
        let mut path_stack = Vec::new();
        self.traverse_and_extract(
            value,
            &mut path_stack,
            hostname_detector,
            sid_detector,
            domain_detector,
            &mut mappings,
        );
        mappings
    }

    fn traverse_and_extract(
        &self,
        val: &Value,
        path: &mut Vec<String>,
        hostname_detector: &HostnameDetector,
        sid_detector: &WindowsSidDetector,
        domain_detector: &DomainDetector,
        mappings: &mut Vec<Mapping>,
    ) {
        match val {
            Value::Object(map) => {
                for (k, v) in map {
                    path.push(k.clone());
                    self.traverse_and_extract(
                        v,
                        path,
                        hostname_detector,
                        sid_detector,
                        domain_detector,
                        mappings,
                    );
                    path.pop();
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    self.traverse_and_extract(
                        item,
                        path,
                        hostname_detector,
                        sid_detector,
                        domain_detector,
                        mappings,
                    );
                }
            }
            Value::String(s) => {
                let s_trim = s.trim();
                if s_trim.is_empty() {
                    return;
                }

                let current_key = path.last().map_or("", String::as_str);
                let current_key_lower = current_key.to_lowercase();
                let in_security = Self::is_security_event_path(path);
                let full_path_lower = path
                    .iter()
                    .map(|segment| segment.to_lowercase())
                    .collect::<Vec<_>>()
                    .join(".");

                // 1. Claves y rutas que NUNCA deben ofuscarse
                if Self::is_protected_json_path(path, s_trim) {
                    mappings.push(Mapping::new(s_trim, "=", DetectorType::GenericToken));
                    return;
                }

                // 2. InternetMessageId: transformar respetando la estructura y dominio corporativo
                if current_key_lower == "internetmessageid" {
                    let pseudonym = Self::anonymize_internet_message_id(s_trim);
                    mappings.push(Mapping::new(
                        s_trim,
                        pseudonym,
                        DetectorType::Custom("InternetMessageId".to_string()),
                    ));
                    return;
                }

                // 3. Claves forzadas: Hostnames / Servidores
                let is_agent_or_manager = full_path_lower.ends_with("agent.name")
                    || full_path_lower.ends_with("manager.name");
                let is_workstation_or_computer = current_key_lower == "workstationname"
                    || (current_key_lower == "computer" && in_security);

                if (is_agent_or_manager || is_workstation_or_computer)
                    && !mappings.iter().any(|m| m.original == s_trim)
                {
                    // Si contiene un FQDN con dominio (ej: HOST05.acme.local)
                    let pseudo = if s_trim.contains('.') {
                        let parts: Vec<&str> = s_trim.splitn(2, '.').collect();
                        let host_part = parts[0];
                        let domain_part = parts[1];

                        let host_pseudo = if let Some(existing) =
                            mappings.iter().find(|m| m.original == host_part)
                        {
                            existing.pseudonym.clone()
                        } else {
                            let hp = hostname_detector.generate_pseudonym(host_part);
                            mappings.push(Mapping::new(
                                host_part,
                                hp.clone(),
                                DetectorType::Hostname,
                            ));
                            hp
                        };

                        if crate::stopwords::is_known_vendor_domain(domain_part) {
                            format!("{host_pseudo}.{domain_part}")
                        } else {
                            let domain_pseudo = if let Some(existing) =
                                mappings.iter().find(|m| m.original == domain_part)
                            {
                                existing.pseudonym.clone()
                            } else {
                                let dp = domain_detector.generate_pseudonym(domain_part);
                                mappings.push(Mapping::new(
                                    domain_part,
                                    dp.clone(),
                                    DetectorType::DomainFqdn,
                                ));
                                dp
                            };
                            format!("{host_pseudo}.{domain_pseudo}")
                        }
                    } else {
                        hostname_detector.generate_pseudonym(s_trim)
                    };
                    mappings.push(Mapping::new(s_trim, pseudo, DetectorType::Hostname));
                    return;
                }

                // 4. Claves forzadas: Dominios Windows NetBIOS
                if (current_key_lower == "targetdomainname"
                    || (current_key_lower == "domain" && in_security))
                    && !mappings.iter().any(|m| m.original == s_trim)
                {
                    let is_standard_sys = matches!(
                        s_trim.to_uppercase().as_str(),
                        "NT AUTHORITY" | "BUILTIN" | "WORKGROUP" | "-" | "."
                    );
                    if is_standard_sys || crate::stopwords::is_known_vendor_domain(s_trim) {
                        mappings.push(Mapping::new(s_trim, "=", DetectorType::DomainFqdn));
                    } else {
                        let pseudo = format!("DOMAIN_{:04X}", rand::random::<u16>());
                        mappings.push(Mapping::new(s_trim, pseudo, DetectorType::DomainFqdn));
                    }
                    return;
                }

                // 5. Claves forzadas: Nombres de usuario Windows
                if (current_key_lower == "targetusername" || current_key_lower == "subjectusername")
                    && !mappings.iter().any(|m| m.original == s_trim)
                {
                    let pseudo = format!("user_{:04x}", rand::random::<u16>());
                    mappings.push(Mapping::new(s_trim, pseudo, DetectorType::GenericToken));
                    return;
                }

                // 6. Claves forzadas: SIDs Windows
                if (current_key_lower == "targetusersid" || current_key_lower == "subjectusersid")
                    && !mappings.iter().any(|m| m.original == s_trim)
                {
                    if crate::stopwords::is_protected_sid(s_trim) {
                        mappings.push(Mapping::new(s_trim, "=", DetectorType::WindowsSid));
                    } else {
                        let pseudo = sid_detector.generate_pseudonym(s_trim);
                        mappings.push(Mapping::new(s_trim, pseudo, DetectorType::WindowsSid));
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Anonimiza un InternetMessageId preservando el dominio base de proveedores conocidos
    /// y ofuscando completamente los dominios corporativos o de Active Directory.
    pub fn anonymize_internet_message_id(raw_id: &str) -> String {
        let trimmed = raw_id.trim();
        let unwrapped = trimmed.trim_start_matches('<').trim_end_matches('>');
        let has_angles = trimmed.starts_with('<') && trimmed.ends_with('>');

        if let Some((_local, domain)) = unwrapped.split_once('@') {
            let rnd_id: u64 = rand::random();
            let new_local = format!("MSGID_{rnd_id:016X}");

            let new_domain = if crate::stopwords::is_known_vendor_domain(domain) {
                // Preservar la parte del dominio base del vendor conocido (ej: *.example.com o *.outlook.com)
                let domain_parts: Vec<&str> = domain.split('.').collect();
                if domain_parts.len() >= 3 {
                    let base_len = if domain.contains(".example.com") {
                        3
                    } else {
                        2
                    };
                    let split_idx = domain_parts.len().saturating_sub(base_len);
                    let preserved_base = domain_parts[split_idx..].join(".");
                    let internal_parts = &domain_parts[..split_idx];
                    let mut anon_internals = Vec::new();
                    for (i, _) in internal_parts.iter().enumerate() {
                        anon_internals.push(format!("sub{i}"));
                    }
                    if anon_internals.is_empty() {
                        preserved_base
                    } else {
                        format!("{}.{preserved_base}", anon_internals.join("."))
                    }
                } else {
                    domain.to_string()
                }
            } else {
                // Si es un dominio corporativo / AD (ej: correo.empresa.local), ofuscarlo al 100%
                let domain_detector = DomainDetector::new();
                domain_detector.generate_pseudonym(domain)
            };

            let res = format!("{new_local}@{new_domain}");
            if has_angles { format!("<{res}>") } else { res }
        } else {
            let rnd_id: u64 = rand::random();
            format!("<MSGID_{rnd_id:016X}>")
        }
    }

    /// Procesa y ofusca el contenido de un documento JSON respetando las claves.
    pub fn process_json(
        &self,
        text: &str,
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
    ) -> Result<(String, usize), ObfuscationError> {
        self.process_json_with_substring_keys(
            text,
            replacement_map,
            strict_word_boundaries,
            &std::collections::HashSet::new(),
        )
    }

    /// Variante de `process_json` que permite omitir límites de palabra para claves específicas.
    pub fn process_json_with_substring_keys(
        &self,
        text: &str,
        replacement_map: &HashMap<String, String>,
        strict_word_boundaries: bool,
        substring_keys: &std::collections::HashSet<String>,
    ) -> Result<(String, usize), ObfuscationError> {
        let replacer = CompiledReplacer::new_with_substring_keys(
            replacement_map,
            strict_word_boundaries,
            substring_keys,
        );
        self.process_json_with_replacer(text, &replacer)
    }

    /// Procesa JSON/NDJSON reutilizando un `CompiledReplacer` precompilado.
    pub fn process_json_with_replacer(
        &self,
        text: &str,
        replacer: &CompiledReplacer,
    ) -> Result<(String, usize), ObfuscationError> {
        let mut stream = Self::parse_json_stream(text);
        if stream.len() > 1 {
            let mut total_replacements = 0;
            let mut lines = Vec::with_capacity(stream.len());
            for mut item in stream {
                if !replacer.is_empty() {
                    let mut path_stack = Vec::new();
                    self.traverse_and_replace(
                        &mut item,
                        &mut path_stack,
                        replacer,
                        &mut total_replacements,
                    );
                }
                lines.push(serde_json::to_string(&item).map_err(ObfuscationError::JsonError)?);
            }
            return Ok((lines.join("\n"), total_replacements));
        }

        let mut parsed: Value = if let Some(single) = stream.pop() {
            single
        } else {
            serde_json::from_str(text).map_err(ObfuscationError::JsonError)?
        };

        let mut total_replacements = 0;
        if !replacer.is_empty() {
            let mut path_stack = Vec::new();
            self.traverse_and_replace(
                &mut parsed,
                &mut path_stack,
                replacer,
                &mut total_replacements,
            );
        }

        let output = if text.contains('\n') {
            serde_json::to_string_pretty(&parsed).map_err(ObfuscationError::JsonError)?
        } else {
            serde_json::to_string(&parsed).map_err(ObfuscationError::JsonError)?
        };

        Ok((output, total_replacements))
    }

    fn traverse_and_replace(
        &self,
        val: &mut Value,
        path: &mut Vec<String>,
        replacer: &CompiledReplacer,
        counter: &mut usize,
    ) {
        match val {
            Value::Object(map) => {
                // Las claves (keys) NUNCA se tocan, solo se recorren los valores
                for (key, value) in map.iter_mut() {
                    path.push(key.clone());
                    self.traverse_and_replace(value, path, replacer, counter);
                    path.pop();
                }
            }
            Value::Array(arr) => {
                for item in arr.iter_mut() {
                    self.traverse_and_replace(item, path, replacer, counter);
                }
            }
            Value::String(s) => {
                // Si la ruta y valor corresponden a un campo técnico protegido en logs de seguridad, omitir
                if Self::is_protected_json_path(path, s) {
                    return;
                }

                let (replaced, count) = replacer.replace(s);
                if count > 0 {
                    *s = replaced;
                    *counter += count;
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LexiConfig;
    use crate::engine::ObfuscatorEngine;
    use crate::models::FormatType;

    #[test]
    fn test_wazuh_event_obfuscation_and_preservation() {
        let json_input = r#"{
  "_index": "wazuh-alerts-4.x-2026.10.15",
  "agent": {
    "ip": "10.165.120.2",
    "name": "SRVF_002",
    "id": "007"
  },
  "manager": {
    "name": "wazuh"
  },
  "InternetMessageId": "<GV4PR07MB75414463CD6E1D812AE9C6E93EB29C2@GV4PR07MB754144.eurprd07.service-2dcc9961.example.com>",
  "data": {
    "win": {
      "eventdata": {
        "keywords": "0x80000000000000",
        "targetLogonId": "0x2aeea762",
        "targetDomainName": "ACME",
        "targetUserName": "visitas1",
        "targetUserSid": "S-1-5-21-390018920-242333331-881753101-2111",
        "workstationName": "COM00201",
        "nullSid": "S-1-0-0"
      },
      "system": {
        "computer": "service-4d975860.example.com"
      }
    }
  }
}"#;

        let config = LexiConfig::default();
        let mut engine = ObfuscatorEngine::new(config);

        // 1. Escanear y registrar entidades
        let mappings = engine
            .scan_and_register_mappings(json_input)
            .expect("Scan falló");
        assert!(
            !mappings.is_empty(),
            "Debe detectar mapeos en el JSON de Wazuh"
        );

        // 2. Ofuscar
        let (obfuscated, report) = engine
            .obfuscate_text(json_input, FormatType::Json)
            .expect("Ofuscación falló");

        assert!(report.replacements_applied > 0);

        // 3. Verificaciones de protección (NUNCA deben ofuscarse)
        assert!(
            obfuscated.contains("0x80000000000000"),
            "keywords no debe ofuscarse"
        );
        assert!(
            obfuscated.contains("0x2aeea762"),
            "targetLogonId no debe ofuscarse"
        );
        assert!(obfuscated.contains("S-1-0-0"), "S-1-0-0 no debe ofuscarse");

        // 4. Verificaciones de ofuscación forzada
        assert!(
            !obfuscated.contains("SRVF_002"),
            "agent.name debe ofuscarse"
        );
        assert!(
            !obfuscated.contains("\"wazuh\""),
            "manager.name debe ofuscarse"
        );
        assert!(
            !obfuscated.contains("\"visitas1\""),
            "targetUserName debe ofuscarse"
        );
        assert!(
            !obfuscated.contains("\"ACME\""),
            "targetDomainName debe ofuscarse"
        );
        assert!(
            !obfuscated.contains("\"COM00201\""),
            "workstationName debe ofuscarse"
        );
        assert!(
            !obfuscated.contains("S-1-5-21-390018920-242333331-881753101-2111"),
            "targetUserSid debe ofuscarse"
        );

        // 5. Verificación de InternetMessageId: debe anonimizar local y preservar base
        assert!(
            !obfuscated.contains("GV4PR07MB75414463CD6E1D812AE9C6E93EB29C2"),
            "Local part de InternetMessageId debe ofuscarse"
        );
        assert!(
            obfuscated.contains(".service-2dcc9961.example.com"),
            "Dominio base de InternetMessageId debe preservarse"
        );

        // 6. Desofuscación determinista 100% reversible
        let (restored, _) = engine
            .deobfuscate_text(&obfuscated, FormatType::Json)
            .expect("Desofuscación falló");

        let parsed_orig: serde_json::Value = serde_json::from_str(json_input).unwrap();
        let parsed_restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(
            parsed_orig, parsed_restored,
            "La desofuscación debe restaurar exactamente el JSON original"
        );
    }

    #[test]
    fn test_generic_siem_event_obfuscation_and_preservation() {
        let json_input = r#"{
  "winlog": {
    "event_data": {
      "targetUserName": "administrador",
      "targetDomainName": "CORP",
      "workstationName": "PC-FINANZAS",
      "targetUserSid": "S-1-5-21-123456789-987654321-123456789-500",
      "targetLogonId": "0x3f12a9",
      "keywords": "0x80000000000000",
      "nullSid": "S-1-0-0"
    }
  }
}"#;

        let config = LexiConfig::default();
        let mut engine = ObfuscatorEngine::new(config);

        let mappings = engine
            .scan_and_register_mappings(json_input)
            .expect("Scan falló");
        assert!(!mappings.is_empty());

        let (obfuscated, report) = engine
            .obfuscate_text(json_input, FormatType::Json)
            .expect("Ofuscación falló");

        assert!(report.replacements_applied > 0);

        // Claves protegidas no deben ofuscarse
        assert!(obfuscated.contains("0x80000000000000"));
        assert!(obfuscated.contains("0x3f12a9"));
        assert!(obfuscated.contains("S-1-0-0"));

        // Campos forzados deben ofuscarse
        assert!(!obfuscated.contains("\"administrador\""));
        assert!(!obfuscated.contains("\"CORP\""));
        assert!(!obfuscated.contains("\"PC-FINANZAS\""));
        assert!(!obfuscated.contains("S-1-5-21-123456789-987654321-123456789-500"));

        // Desofuscación 100% reversible
        let (restored, _) = engine
            .deobfuscate_text(&obfuscated, FormatType::Json)
            .expect("Desofuscación falló");

        let parsed_orig: serde_json::Value = serde_json::from_str(json_input).unwrap();
        let parsed_restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(parsed_orig, parsed_restored);
    }

    #[test]
    fn test_business_json_keywords_not_skipped() {
        let json_input = r#"{
  "article": {
    "title": "Informe trimestral",
    "keywords": "servidor 192.168.1.50 confidencial"
  }
}"#;

        let config = LexiConfig::default();
        let mut engine = ObfuscatorEngine::new(config);

        let mappings = engine
            .scan_and_register_mappings(json_input)
            .expect("Scan falló");
        assert!(!mappings.is_empty(), "Debe detectar la IP en keywords");

        let (obfuscated, report) = engine
            .obfuscate_text(json_input, FormatType::Json)
            .expect("Ofuscación falló");

        assert!(report.replacements_applied > 0);
        assert!(
            !obfuscated.contains("192.168.1.50"),
            "La IP en keywords de un JSON de negocio sí debe ofuscarse"
        );

        // Desofuscación 100% reversible
        let (restored, _) = engine
            .deobfuscate_text(&obfuscated, FormatType::Json)
            .expect("Desofuscación falló");

        let parsed_orig: serde_json::Value = serde_json::from_str(json_input).unwrap();
        let parsed_restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(parsed_orig, parsed_restored);
    }

    #[test]
    fn test_multiple_wazuh_alerts_ndjson() {
        let ndjson_input = "{\"_index\":\"wazuh-alerts-4.x\",\"agent\":{\"name\":\"AGENT_ALPHA\",\"ip\":\"10.0.0.5\"},\"data\":{\"win\":{\"eventdata\":{\"targetUserName\":\"admin_john\"}}}}\n{\"_index\":\"wazuh-alerts-4.x\",\"agent\":{\"name\":\"AGENT_BETA\",\"ip\":\"10.0.0.6\"},\"data\":{\"win\":{\"eventdata\":{\"targetUserName\":\"admin_sarah\"}}}}";

        let config = LexiConfig::default();
        let mut engine = ObfuscatorEngine::new(config);

        let mappings = engine
            .scan_and_register_mappings(ndjson_input)
            .expect("Scan de stream NDJSON falló");

        assert!(
            mappings.len() >= 4,
            "Debe extraer mappings de ambas alertas (hostnames, IPs y usuarios), encontrados: {}",
            mappings.len()
        );

        let (obfuscated, report) = engine
            .obfuscate_text(ndjson_input, FormatType::Json)
            .expect("Ofuscación NDJSON falló");

        assert!(report.replacements_applied >= 4);
        assert!(!obfuscated.contains("AGENT_ALPHA"));
        assert!(!obfuscated.contains("AGENT_BETA"));
        assert!(!obfuscated.contains("10.0.0.5"));
        assert!(!obfuscated.contains("10.0.0.6"));
        assert!(!obfuscated.contains("admin_john"));
        assert!(!obfuscated.contains("admin_sarah"));

        // Verificar que cada línea sigue siendo un JSON independiente válido
        let stream = JsonAdapter::parse_json_stream(&obfuscated);
        assert_eq!(
            stream.len(),
            2,
            "El resultado debe tener exactamente 2 objetos JSON en el flujo"
        );

        // Desofuscación 100% reversible
        let (restored, _) = engine
            .deobfuscate_text(&obfuscated, FormatType::Json)
            .expect("Desofuscación NDJSON falló");

        let stream_restored = JsonAdapter::parse_json_stream(&restored);
        let stream_original = JsonAdapter::parse_json_stream(ndjson_input);
        assert_eq!(stream_original, stream_restored);
    }

    #[test]
    fn test_ad_domain_and_vendor_preservation() {
        let json_input = r#"{
  "agent": {
    "name": "DC01.corp.acme.local"
  },
  "data": {
    "win": {
      "system": {
        "channel": "Security"
      },
      "eventdata": {
        "workstationName": "PC-FINANCE.ad.empresa.lan",
        "targetDomainName": "CORP",
        "subjectDomainName": "NT AUTHORITY",
        "cloudEndpoint": "login.microsoftonline.com",
        "telemetryServer": "telemetry.wazuh.com",
        "internetMessageId": "<ABC123XYZ@correo.empresa.local>"
      }
    }
  }
}"#;

        let config = LexiConfig::default();
        let mut engine = ObfuscatorEngine::new(config);

        let mappings = engine
            .scan_and_register_mappings(json_input)
            .expect("Scan falló");
        assert!(!mappings.is_empty());

        let (obfuscated, report) = engine
            .obfuscate_text(json_input, FormatType::Json)
            .expect("Ofuscación falló");

        assert!(report.replacements_applied > 0);

        // 1. Dominios de Active Directory y corporativos DEBEN estar completamente ofuscados
        assert!(!obfuscated.contains("DC01.corp.acme.local"));
        assert!(!obfuscated.contains("corp.acme.local"));
        assert!(!obfuscated.contains("PC-FINANCE.ad.empresa.lan"));
        assert!(!obfuscated.contains("ad.empresa.lan"));
        assert!(!obfuscated.contains(r#""targetDomainName": "CORP""#));
        assert!(!obfuscated.contains("correo.empresa.local"));

        // 2. Dominios de Microsoft y proveedores conocidos DEBEN mantenerse intactos
        assert!(obfuscated.contains("login.microsoftonline.com"));
        assert!(obfuscated.contains("telemetry.wazuh.com"));

        // 3. Dominios del sistema como NT AUTHORITY DEBEN mantenerse intactos
        assert!(obfuscated.contains("NT AUTHORITY"));

        // 4. Desofuscación 100% determinista y reversible
        let (restored, _) = engine
            .deobfuscate_text(&obfuscated, FormatType::Json)
            .expect("Desofuscación falló");

        let parsed_orig: serde_json::Value = serde_json::from_str(json_input).unwrap();
        let parsed_restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(parsed_orig, parsed_restored);
    }
}
