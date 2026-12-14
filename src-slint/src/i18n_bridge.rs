//! Puente de internacionalización que reutiliza los catálogos JSON de `ui/src/locales/`.

use serde_json::Value;
use std::sync::OnceLock;

const ES_JSON: &str = include_str!("../../ui/src/locales/es.json");
const EN_JSON: &str = include_str!("../../ui/src/locales/en.json");
const FR_JSON: &str = include_str!("../../ui/src/locales/fr.json");
const DE_JSON: &str = include_str!("../../ui/src/locales/de.json");
const IT_JSON: &str = include_str!("../../ui/src/locales/it.json");
const ZH_JSON: &str = include_str!("../../ui/src/locales/zh.json");

static ES_CATALOG: OnceLock<Value> = OnceLock::new();
static EN_CATALOG: OnceLock<Value> = OnceLock::new();
static FR_CATALOG: OnceLock<Value> = OnceLock::new();
static DE_CATALOG: OnceLock<Value> = OnceLock::new();
static IT_CATALOG: OnceLock<Value> = OnceLock::new();
static ZH_CATALOG: OnceLock<Value> = OnceLock::new();

fn parse_catalog(raw: &str, lang: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => val,
        Err(err) => {
            log::error!("Failed to parse embedded locale '{lang}': {err}");
            Value::Null
        }
    }
}

fn catalog_for(lang: &str) -> &'static Value {
    match lang.trim().to_ascii_lowercase().as_str() {
        "es" => ES_CATALOG.get_or_init(|| parse_catalog(ES_JSON, "es")),
        "fr" => FR_CATALOG.get_or_init(|| parse_catalog(FR_JSON, "fr")),
        "de" => DE_CATALOG.get_or_init(|| parse_catalog(DE_JSON, "de")),
        "it" => IT_CATALOG.get_or_init(|| parse_catalog(IT_JSON, "it")),
        "zh" => ZH_CATALOG.get_or_init(|| parse_catalog(ZH_JSON, "zh")),
        _ => EN_CATALOG.get_or_init(|| parse_catalog(EN_JSON, "en")),
    }
}

fn lookup_nested<'a>(root: &'a Value, key: &str) -> Option<&'a str> {
    let mut current = root;
    for segment in key.split('.') {
        current = current.get(segment)?;
    }
    current.as_str()
}

/// Resuelve una clave dot-separated (ej. `"common.save"`) en el idioma solicitado,
/// con fallback automático a inglés (`en`) y, en último término, a la propia clave.
#[must_use]
pub fn tr(lang: &str, key: &str) -> String {
    if let Some(found) = lookup_nested(catalog_for(lang), key) {
        return found.to_string();
    }
    if !lang.eq_ignore_ascii_case("en")
        && let Some(fallback) = lookup_nested(catalog_for("en"), key)
    {
        return fallback.to_string();
    }
    key.to_string()
}

/// Idiomas soportados por el puente i18n de Slint.
pub const SUPPORTED_LANGUAGES: [&str; 6] = ["es", "en", "fr", "de", "it", "zh"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_spanish_and_english_keys() {
        assert!(!tr("es", "common.save").is_empty());
        assert!(!tr("en", "common.save").is_empty());
        assert_eq!(tr("unknown", "nonexistent.key"), "nonexistent.key");
    }
}
