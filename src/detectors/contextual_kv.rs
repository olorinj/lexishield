//! Detector contextual de pares clave-valor para logs (KVP/Logfmt/CEF/Syslog),
//! atributos/etiquetas XML (`user="DATOS"`, `<user>DATOS</user>`) y YAML (`user: DATOS`).

use crate::config::ContextualKeysConfig;
use crate::models::{DetectorType, Mapping};
use crate::stopwords::is_protected_word;
use rand::Rng;
use regex::Regex;
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::LazyLock;

// 1. Pares KVP en logs y atributos XML: key="VAL", key='VAL', key=VAL
static KVP_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?:^|[\s,;|(\[{<])([A-Za-z_][A-Za-z0-9_.\-]{1,40})\s*=\s*(?:"([^"\r\n]{2,128})"|'([^'\r\n]{2,128})'|([^\s,;|)\]}<>'"`]{2,128}))"#,
    )
    .expect("Regex KVP/XML válida")
});

// 2. Etiquetas XML simples: <user>DATOS</user>, <ns:username attr="x">DATOS</ns:username>
static XML_TAG_VALUE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)<(?:[A-Za-z0-9_.\-]+:)?([A-Za-z_][A-Za-z0-9_.\-]{1,40})(?:\s[^>]*)?>([^<\r\n]{2,128})</(?:[A-Za-z0-9_.\-]+:)?([A-Za-z_][A-Za-z0-9_.\-]{1,40})>",
    )
    .expect("Regex XML tag value válida")
});

// 3. Pares YAML por línea: `  user: DATOS` o `- username: "DATOS"`
static YAML_KV_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?m)^[ \t]*(?:-[ \t]+)?([A-Za-z_][A-Za-z0-9_.\-]{1,40})[ \t]*:[ \t]+(?:"([^"\r\n]{2,128})"|'([^'\r\n]{2,128})'|([^#\r\n{}\[\]]{2,128}))"#,
    )
    .expect("Regex YAML KV válida")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KvCategory {
    Identity,
    Secret,
    Infra,
    Org,
}

/// Detector contextual configurable para claves conocidas en logs, XML y YAML.
#[derive(Debug, Clone)]
pub struct ContextualKvDetector {
    enabled: bool,
    identity_keys: HashSet<String>,
    secret_keys: HashSet<String>,
    infra_keys: HashSet<String>,
    org_keys: HashSet<String>,
    ignored_values: HashSet<String>,
}

impl Default for ContextualKvDetector {
    fn default() -> Self {
        Self::from_config(&ContextualKeysConfig::default())
    }
}

impl ContextualKvDetector {
    pub fn from_config(cfg: &ContextualKeysConfig) -> Self {
        let to_set = |items: &[String]| -> HashSet<String> {
            items
                .iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        };

        Self {
            enabled: cfg.enabled,
            identity_keys: to_set(&cfg.identity_keys),
            secret_keys: to_set(&cfg.secret_keys),
            infra_keys: to_set(&cfg.infra_keys),
            org_keys: to_set(&cfg.org_keys),
            ignored_values: to_set(&cfg.ignored_values),
        }
    }

    fn classify_key(&self, key: &str) -> Option<KvCategory> {
        let lower = key.to_ascii_lowercase();
        if self.identity_keys.contains(&lower) {
            Some(KvCategory::Identity)
        } else if self.secret_keys.contains(&lower) {
            Some(KvCategory::Secret)
        } else if self.infra_keys.contains(&lower) {
            Some(KvCategory::Infra)
        } else if self.org_keys.contains(&lower) {
            Some(KvCategory::Org)
        } else {
            None
        }
    }

    /// Comprueba si un valor es una plantilla (`${VAR}`, `{{var}}`, `%VAR%`, `$ENV_VAR`)
    /// o un literal genérico/sistema que debe excluirse.
    fn is_ignored_value(&self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.len() < 2 {
            return true;
        }
        // Plantillas de variables de entorno o motores de templates
        if (trimmed.contains("${") && trimmed.contains('}'))
            || (trimmed.contains("{{") && trimmed.contains("}}"))
            || (trimmed.starts_with('%') && trimmed.ends_with('%') && trimmed.len() >= 3)
            || (trimmed.starts_with('$')
                && trimmed.len() >= 3
                && trimmed[1..]
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
        {
            return true;
        }
        // Valores enmascarados o puramente simbólicos
        if trimmed
            .chars()
            .all(|c| matches!(c, '*' | '-' | '_' | '.' | '=' | '?' | 'x' | 'X'))
        {
            return true;
        }
        // Números cortos (< 3 dígitos)
        if trimmed.len() < 3 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
        // Dejar que detectores nativos más precisos manejen IPs, correos, URLs o rutas completas
        if trimmed.parse::<IpAddr>().is_ok()
            || trimmed.contains('@')
            || trimmed.contains("://")
            || trimmed.contains('\\')
            || trimmed.starts_with('/')
        {
            return true;
        }

        let lower = trimmed.to_ascii_lowercase();
        if self.ignored_values.contains(&lower) {
            return true;
        }
        if matches!(
            lower.as_str(),
            "true" | "false" | "null" | "none" | "nil" | "n/a" | "na" | "undefined" | "empty"
        ) {
            return true;
        }
        if is_protected_word(trimmed) {
            return true;
        }

        false
    }

    fn build_mapping(value: &str, category: KvCategory) -> Mapping {
        let mut rng = rand::thread_rng();
        match category {
            KvCategory::Identity => {
                let id: u16 = rng.gen_range(0x1000..0xFFFF);
                Mapping::new(
                    value,
                    format!("user_{id:04x}"),
                    DetectorType::Custom("Username".to_string()),
                )
            }
            KvCategory::Secret => {
                let id: u32 = rng.gen_range(0x1000_0000..0xFFFF_FFFF);
                Mapping::new(value, format!("sec_{id:08x}"), DetectorType::SecretKey)
            }
            KvCategory::Infra => {
                let id: u16 = rng.gen_range(0x1000..0xFFFF);
                Mapping::new(value, format!("host-anon-{id:04x}"), DetectorType::Hostname)
            }
            KvCategory::Org => {
                let id: u16 = rng.gen_range(0x1000..0xFFFF);
                Mapping::new(
                    value,
                    format!("org_{id:04x}"),
                    DetectorType::Custom("Organization".to_string()),
                )
            }
        }
    }

    /// Extrae mapeos contextuales desde logs (KVP/Logfmt/CEF), XML y YAML.
    pub fn extract_mappings(&self, text: &str) -> Vec<Mapping> {
        if !self.enabled || text.is_empty() {
            return Vec::new();
        }

        let mut results = Vec::new();
        let mut seen_originals: HashSet<String> = HashSet::new();

        let mut try_push = |key: &str, raw_val: &str| {
            let Some(category) = self.classify_key(key) else {
                return;
            };
            let val = raw_val.trim();
            if self.is_ignored_value(val) {
                return;
            }
            if seen_originals.insert(val.to_string()) {
                results.push(Self::build_mapping(val, category));
            }
        };

        // 1. Pares KVP en logs y atributos XML: user="DATOS", username='jgarcia', suser=perez
        for cap in KVP_ATTR_REGEX.captures_iter(text) {
            let key = cap.get(1).map_or("", |m| m.as_str());
            let val = cap
                .get(2)
                .or_else(|| cap.get(3))
                .or_else(|| cap.get(4))
                .map_or("", |m| m.as_str());
            try_push(key, val);
        }

        // 2. Etiquetas XML simples: <user>DATOS</user>
        for cap in XML_TAG_VALUE_REGEX.captures_iter(text) {
            let open_tag = cap.get(1).map_or("", |m| m.as_str());
            let val = cap.get(2).map_or("", |m| m.as_str());
            let close_tag = cap.get(3).map_or("", |m| m.as_str());
            if open_tag.eq_ignore_ascii_case(close_tag) {
                try_push(open_tag, val);
            }
        }

        // 3. Pares YAML por línea: `user: DATOS` / `username: "DATOS"`
        for cap in YAML_KV_REGEX.captures_iter(text) {
            let key = cap.get(1).map_or("", |m| m.as_str());
            let val = cap
                .get(2)
                .or_else(|| cap.get(3))
                .or_else(|| cap.get(4))
                .map_or("", |m| m.as_str())
                .trim();
            // Evitar confundir URLs o bloques multilínea YAML (`|`, `>`)
            if val.starts_with("//") || val == "|" || val == ">" {
                continue;
            }
            try_push(key, val);
        }

        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LexiConfig;
    use crate::engine::ObfuscatorEngine;
    use crate::models::FormatType;

    #[test]
    fn test_contextual_kv_logs_xml_yaml_and_exclusions() {
        let det = ContextualKvDetector::default();
        let sample = r#"
2026-12-15 INFO auth user="DATOS" suser=jgarcia db_host=srv-sql01 api_token="tok_secret_99"
<config user="MariaLopez"><password>S3cr3tPass!</password><client>AcmeCorp</client></config>
username: CarlosAdmin
server: srv-app01
password: "${DB_PASS}"
token: "{{vault_tok}}"
owner: root
host: localhost
login: %USERNAME%
enabled: true
"#;

        let found = det.extract_mappings(sample);
        let originals: HashSet<&str> = found.iter().map(|m| m.original.as_str()).collect();

        assert!(originals.contains("DATOS"), "Debe detectar user=\"DATOS\"");
        assert!(originals.contains("jgarcia"), "Debe detectar suser=jgarcia");
        assert!(
            originals.contains("srv-sql01"),
            "Debe detectar db_host=srv-sql01"
        );
        assert!(
            originals.contains("tok_secret_99"),
            "Debe detectar api_token"
        );
        assert!(
            originals.contains("MariaLopez"),
            "Debe detectar atributo XML user="
        );
        assert!(
            originals.contains("S3cr3tPass!"),
            "Debe detectar etiqueta XML <password>"
        );
        assert!(
            originals.contains("AcmeCorp"),
            "Debe detectar etiqueta XML <client>"
        );
        assert!(
            originals.contains("CarlosAdmin"),
            "Debe detectar YAML username:"
        );
        assert!(
            originals.contains("srv-app01"),
            "Debe detectar YAML server:"
        );

        // Exclusiones obligatorias
        assert!(!originals.contains("${DB_PASS}"));
        assert!(!originals.contains("{{vault_tok}}"));
        assert!(!originals.contains("root"));
        assert!(!originals.contains("localhost"));
        assert!(!originals.contains("%USERNAME%"));
        assert!(!originals.contains("true"));
    }

    #[test]
    fn test_hybrid_partial_path_and_url_obfuscation_roundtrip() {
        let mut engine = ObfuscatorEngine::new(LexiConfig::default());
        let input = r#"user="DATOS" path=C:\Users\DATOS\Documentos\informe.docx url=https://portal.miempresa.local/users/DATOS/perfil"#;

        engine.scan_and_register_mappings(input).unwrap();
        let (protected, _) = engine.obfuscate_text(input, FormatType::Plaintext).unwrap();

        let datos_pseudo = engine
            .manager
            .get_mapping("DATOS")
            .expect("DATOS debe estar mapeado")
            .pseudonym
            .clone();

        // La estructura de la ruta y de la URL debe preservarse ofuscando solo las partes sensibles
        assert!(!protected.contains("DATOS"));
        assert!(!protected.contains("informe.docx"));
        assert!(!protected.contains("portal.miempresa.local"));
        assert!(
            protected.contains(&format!(r"C:\Users\{datos_pseudo}\Documentos\")),
            "Ruta parcial esperada en salida: {protected}"
        );
        assert!(
            protected.contains(&format!("/users/{datos_pseudo}/perfil")),
            "URL parcial esperada en salida: {protected}"
        );

        // Restauración 100% biyectiva
        let (restored, _) = engine
            .deobfuscate_text(&protected, FormatType::Plaintext)
            .unwrap();
        assert_eq!(restored, input);
    }

    #[test]
    fn test_partially_already_obfuscated_path_still_protects_remaining_entities() {
        let mut engine = ObfuscatorEngine::new(LexiConfig::default());
        // Simular que user_a1b2 ya es un pseudónimo activo en la bóveda
        engine
            .manager
            .load_mappings(vec![Mapping::new(
                "juan.perez",
                "user_a1b2",
                DetectorType::Custom("Username".to_string()),
            )])
            .unwrap();

        let input = r"Log en C:\Users\user_a1b2\192.168.10.5\app.log";
        engine.scan_and_register_mappings(input).unwrap();
        let (protected, _) = engine.obfuscate_text(input, FormatType::Plaintext).unwrap();

        // user_a1b2 no debe doble-ofuscarse, y 192.168.10.5 SÍ debe protegerse dentro de la ruta
        assert!(protected.contains("user_a1b2"));
        assert!(!protected.contains("192.168.10.5"));
        assert!(protected.contains(r"C:\Users\user_a1b2\"));
        assert!(protected.ends_with(r"\app.log"));
    }
}
