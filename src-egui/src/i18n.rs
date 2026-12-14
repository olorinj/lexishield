//! Zero-duplication i18n loader reusing `ui/src/locales/*.json` directly.

use serde_json::Value;

const LOCALE_ES: &str = include_str!("../../ui/src/locales/es.json");
const LOCALE_EN: &str = include_str!("../../ui/src/locales/en.json");
const LOCALE_FR: &str = include_str!("../../ui/src/locales/fr.json");
const LOCALE_DE: &str = include_str!("../../ui/src/locales/de.json");
const LOCALE_IT: &str = include_str!("../../ui/src/locales/it.json");
const LOCALE_ZH: &str = include_str!("../../ui/src/locales/zh.json");

/// Supported interface languages `(code, native label)`.
pub const SUPPORTED_LANGS: &[(&str, &str)] = &[
    ("es", "Español"),
    ("en", "English"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("zh", "中文"),
];

/// Translation lookup helper with automatic English fallback.
#[derive(Debug, Clone)]
pub struct I18n {
    lang: String,
    active: Value,
    fallback_en: Value,
}

impl I18n {
    /// Initializes the translator for the requested language code.
    #[must_use]
    pub fn new(lang: &str) -> Self {
        let fallback_en = parse_locale(LOCALE_EN, "en");
        let normalized = normalize_lang(lang);
        let active = load_lang_value(normalized);
        Self {
            lang: normalized.to_string(),
            active,
            fallback_en,
        }
    }

    /// Returns the currently active language code.
    #[must_use]
    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// Switches the active language dictionary dynamically.
    pub fn set_language(&mut self, lang: &str) {
        let normalized = normalize_lang(lang);
        if self.lang != normalized {
            self.lang = normalized.to_string();
            self.active = load_lang_value(normalized);
        }
    }

    /// Looks up a dotted translation key (e.g. `"tabs.studio"`), falling back to English,
    /// and finally to the raw key if missing.
    #[must_use]
    pub fn t(&self, key: &str) -> String {
        if let Some(found) = lookup_dotted(&self.active, key) {
            return found.to_string();
        }
        if let Some(found) = lookup_dotted(&self.fallback_en, key) {
            return found.to_string();
        }
        key.to_string()
    }
}

fn normalize_lang(lang: &str) -> &'static str {
    let lower = lang.trim().to_ascii_lowercase();
    let short = lower.split(['-', '_']).next().unwrap_or("en");
    match short {
        "es" => "es",
        "fr" => "fr",
        "de" => "de",
        "it" => "it",
        "zh" => "zh",
        _ => "en",
    }
}

fn load_lang_value(lang: &str) -> Value {
    match lang {
        "es" => parse_locale(LOCALE_ES, "es"),
        "fr" => parse_locale(LOCALE_FR, "fr"),
        "de" => parse_locale(LOCALE_DE, "de"),
        "it" => parse_locale(LOCALE_IT, "it"),
        "zh" => parse_locale(LOCALE_ZH, "zh"),
        _ => parse_locale(LOCALE_EN, "en"),
    }
}

fn parse_locale(raw: &str, label: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => val,
        Err(err) => {
            log::error!("Failed to parse embedded locale '{label}': {err}");
            Value::Null
        }
    }
}

fn lookup_dotted<'a>(root: &'a Value, key: &str) -> Option<&'a str> {
    let mut current = root;
    for segment in key.split('.') {
        current = current.get(segment)?;
    }
    current.as_str()
}
