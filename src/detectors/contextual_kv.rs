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

// 4. Connection Strings ADO.NET / ODBC / SQL Server con claves compuestas (User Id=, Data Source=, Initial Catalog=, AccountKey=, etc.)
static CONN_STR_MULTIWORD_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:^|[;"'\s])(User\s+Id|Data\s+Source|Initial\s+Catalog|AccountKey|SharedAccessKey|SharedAccessSignature)\s*=\s*([^;"'\r\n]{2,128})"#,
    )
    .expect("Regex connection string válida")
});

// 5. URIs con credenciales embebidas: postgres://user:pass@host:5432/db, jdbc:..., https://user:pass@host
static URI_CREDS_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?:postgres(?:ql)?|mysql|mariadb|mongodb(?:\+srv)?|redis|rediss|amqp|amqps|mssql|sqlserver|ftp|ftps|sftp|http|https|ldap|ldaps|jdbc:[a-z0-9:]+)://([^:@/\s"'<>]{2,64}):([^@/\s"'<>]{2,128})@([A-Za-z0-9._\-]{2,128})"#,
    )
    .expect("Regex URI credenciales válida")
});

// 6. Parámetros de consulta en URLs (?token=abc&user=jgarcia)
static URL_QUERY_PARAM_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)[?&]([A-Za-z_][A-Za-z0-9_.\-]{1,40})=([^&#\s"'<>]{2,128})"#)
        .expect("Regex URL query param válida")
});

// 7. Cabeceras HTTP de autenticación y cookies de sesión
static HTTP_AUTH_HEADER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^[ \t]*(?:Authorization|Proxy-Authorization)[ \t]*:[ \t]*(?:Bearer|Basic|Token|ApiKey)[ \t]+([A-Za-z0-9+/=._\-]{8,512})",
    )
    .expect("Regex HTTP Authorization válida")
});

static HTTP_API_KEY_HEADER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)^[ \t]*(?:X-API-Key|X-Auth-Token|X-Access-Token)[ \t]*:[ \t]*([^\s\r\n"']{6,256})"#,
    )
    .expect("Regex HTTP API key header válida")
});

static COOKIE_SESSION_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?:JSESSIONID|PHPSESSID|ASP\.NET_SessionId|sessionid|session_id|auth_token|csrf_token)\s*=\s*([^;\s,"'\r\n]{8,256})"#,
    )
    .expect("Regex cookie sesión válida")
});

// 8. Flags CLI frecuentes (--password=..., --token ..., --user=..., --api-key=...)
static CLI_FLAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:^|\s)--(password|passwd|pwd|token|api-key|apikey|secret|user|username|db-pass|db-host|host)(?:=|\s+)(?:"([^"\r\n]{2,128})"|'([^'\r\n]{2,128})'|([^\s"';|&<>]{2,128}))"#,
    )
    .expect("Regex CLI flag válida")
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

        // 4. Connection strings ADO.NET / ODBC / SQL Server (User Id=, Data Source=, Initial Catalog=, AccountKey=)
        for cap in CONN_STR_MULTIWORD_REGEX.captures_iter(text) {
            let raw_key = cap.get(1).map_or("", |m| m.as_str()).to_ascii_lowercase();
            let raw_val = cap.get(2).map_or("", |m| m.as_str()).trim();
            let compact_key: String = raw_key.split_whitespace().collect::<Vec<_>>().join(" ");
            match compact_key.as_str() {
                "user id" => try_push("username", raw_val),
                "initial catalog" => try_push("database", raw_val),
                "data source" => {
                    // En "SRV-SQL01\SQLEXPRESS" o "SRV-SQL01,1433" extraer el nombre de servidor limpio
                    let host_part = raw_val.split(['\\', ',']).next().unwrap_or(raw_val).trim();
                    try_push("server", host_part);
                }
                "accountkey" | "sharedaccesskey" | "sharedaccesssignature" => {
                    try_push("secret", raw_val);
                }
                _ => {}
            }
        }

        // 5. URIs con credenciales embebidas (postgres://user:pass@host:5432/db)
        for cap in URI_CREDS_REGEX.captures_iter(text) {
            let user = cap.get(1).map_or("", |m| m.as_str());
            let pass = cap.get(2).map_or("", |m| m.as_str());
            let host = cap.get(3).map_or("", |m| m.as_str());
            try_push("username", user);
            try_push("password", pass);
            try_push("host", host);
        }

        // 6. Parámetros de consulta en URLs (?token=...&user=...)
        for cap in URL_QUERY_PARAM_REGEX.captures_iter(text) {
            let key = cap.get(1).map_or("", |m| m.as_str());
            let val = cap.get(2).map_or("", |m| m.as_str());
            try_push(key, val);
        }

        // 7. Cabeceras HTTP de autenticación y cookies de sesión
        for cap in HTTP_AUTH_HEADER_REGEX.captures_iter(text) {
            let val = cap.get(1).map_or("", |m| m.as_str()).trim();
            // Dejar que SecretKeyDetector procese JWTs preservando formato 3-segmentos
            if val.starts_with("eyJ") && val.matches('.').count() == 2 {
                continue;
            }
            try_push("secret", val);
        }
        for cap in HTTP_API_KEY_HEADER_REGEX.captures_iter(text) {
            let val = cap.get(1).map_or("", |m| m.as_str()).trim();
            try_push("apikey", val);
        }
        for cap in COOKIE_SESSION_REGEX.captures_iter(text) {
            let val = cap.get(1).map_or("", |m| m.as_str()).trim();
            try_push("token", val);
        }

        // 8. Flags CLI (--password=..., --token ..., --user=...)
        for cap in CLI_FLAG_REGEX.captures_iter(text) {
            let raw_flag = cap.get(1).map_or("", |m| m.as_str());
            let norm_key = raw_flag.replace('-', "_");
            let val = cap
                .get(2)
                .or_else(|| cap.get(3))
                .or_else(|| cap.get(4))
                .map_or("", |m| m.as_str());
            try_push(&norm_key, val);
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

    #[test]
    fn test_connection_strings_uri_headers_query_and_cli_roundtrip() {
        let mut engine = ObfuscatorEngine::new(LexiConfig::default());
        let input = concat!(
            "Data Source=SRV-SQL01\\SQLEXPRESS;Initial Catalog=ERP_PROD;User Id=sa_app;Password=MiClaveSuper123!;\n",
            "postgres://pgadmin:PgSecret99@db.miempresa.local:5432/ventas\n",
            "GET /api/v1/export?token=tok_live_987654&user=mgarcia\n",
            "Authorization: Basic dXNlcjpzZWNyZXQ5OQ==\n",
            "X-API-Key: key_custom_alpha_998877\n",
            "deploy --user=ops_bot --password=\"CliPass!42\" --host srv-web02"
        );

        engine.scan_and_register_mappings(input).unwrap();
        let (protected, _) = engine.obfuscate_text(input, FormatType::Plaintext).unwrap();

        for secret in [
            "SRV-SQL01",
            "ERP_PROD",
            "sa_app",
            "MiClaveSuper123!",
            "pgadmin",
            "PgSecret99",
            "db.miempresa.local",
            "tok_live_987654",
            "mgarcia",
            "dXNlcjpzZWNyZXQ5OQ==",
            "key_custom_alpha_998877",
            "ops_bot",
            "CliPass!42",
            "srv-web02",
        ] {
            assert!(
                !protected.contains(secret),
                "El secreto/identificador '{secret}' no se protegió en:\n{protected}"
            );
        }
        // Sintaxis estructural preservada para la IA
        assert!(protected.contains("Data Source="));
        assert!(protected.contains(";Initial Catalog="));
        assert!(protected.contains("postgres://"));
        assert!(protected.contains("Authorization: Basic "));
        assert!(protected.contains("X-API-Key: "));

        let (restored, _) = engine
            .deobfuscate_text(&protected, FormatType::Plaintext)
            .unwrap();
        assert_eq!(restored, input);
    }

    #[test]
    fn test_jwt_and_pem_private_key_roundtrip() {
        let mut engine = ObfuscatorEngine::new(LexiConfig::default());
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6Ikp1YW4gUGVyZXoifQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let input = format!(
            "Authorization: Bearer {jwt}\n-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA7VJTUt9Us8cKjMzEfYyjiWA4R4/M2bS1+fWIcPm15A==\nQ29udGVuaWRvU2VjcmV0b0RlQ2xhdmVQcml2YWRhMTIzNDU2Nzg5MA==\n-----END RSA PRIVATE KEY-----"
        );

        engine.scan_and_register_mappings(&input).unwrap();
        let (protected, _) = engine
            .obfuscate_text(&input, FormatType::Plaintext)
            .unwrap();

        assert!(!protected.contains(jwt));
        assert!(!protected.contains("MIIEpAIBAAKCAQEA"));
        assert!(protected.contains("Authorization: Bearer eyJ_ANON_"));
        assert!(protected.contains("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(protected.contains("PEM_KEY_REDACTED_"));
        assert!(protected.contains("-----END RSA PRIVATE KEY-----"));

        let (restored, _) = engine
            .deobfuscate_text(&protected, FormatType::Plaintext)
            .unwrap();
        assert_eq!(restored, input);
    }

    #[test]
    fn test_case_insensitive_coherence_protect_and_llm_restore() {
        let mut engine = ObfuscatorEngine::new(LexiConfig::default());
        let input = r#"user="DATOS" en SRV-AD-01; luego datos accedió a srv-ad-01 y Srv-Ad-01"#;

        engine.scan_and_register_mappings(input).unwrap();
        let (protected, _) = engine.obfuscate_text(input, FormatType::Plaintext).unwrap();

        let datos_pseudo = engine
            .manager
            .get_mapping("DATOS")
            .expect("DATOS debe existir")
            .pseudonym
            .clone();

        // Todas las variantes de case deben quedar protegidas con el mismo pseudónimo
        assert!(!protected.to_ascii_lowercase().contains("datos"));
        assert!(!protected.to_ascii_lowercase().contains("srv-ad-01"));
        assert_eq!(protected.matches(&datos_pseudo).count(), 2);

        // Simular que el LLM devolvió el pseudónimo en MAYÚSCULAS
        let llm_reply = format!(
            "El usuario {} reinició el nodo.",
            datos_pseudo.to_ascii_uppercase()
        );
        let (restored, _) = engine
            .deobfuscate_text(&llm_reply, FormatType::Plaintext)
            .unwrap();
        assert_eq!(restored, "El usuario DATOS reinició el nodo.");
    }
}
