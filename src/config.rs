//! Gestión de configuración y persistencia según estándares universales en formato TOML.

use crate::detectors::custom::CustomRule;
use crate::encoded_content::EncodedPayloadMode;
use crate::models::{DetectorType, ObfuscationError};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Nombre del directorio de configuración del usuario en su perfil.
pub const USER_CONFIG_DIR_NAME: &str = ".lexishield";
pub const CONFIG_FILE_NAME: &str = "config.toml";
pub const RULES_FILE_NAME: &str = "rules.toml";
pub const IGNORED_DOMAINS_FILE_NAME: &str = "ignored_domains.txt";

/// Plantilla predeterminada y comentada para URLs y dominios excluidos (~/.lexishield/ignored_domains.txt).
pub const DEFAULT_IGNORED_DOMAINS_TXT: &str = r"# ==============================================================================
# URLs y Dominios Excluidos de Protección (~/.lexishield/ignored_domains.txt)
# ==============================================================================
# Las URLs o dominios incluidos en esta lista NUNCA serán protegidos ni alterados
# por LexiShield durante los escaneos (se marcarán automáticamente como omitidos '=').
#
# Puedes añadir un dominio, subdominio o URL completa por línea.
# Las líneas vacías o que comiencen con '#' serán ignoradas.
#
# Ejemplos:
# thehackernews.com
# www.first.org
# httpd.apache.org
# www.incibe.es
# wazuh.com
# github.com
# owasp.org
# nvd.nist.gov
# www.rfc-editor.org
# www.cve.org
# https://mitre.org/

thehackernews.com
www.first.org
httpd.apache.org
www.incibe.es
wazuh.com
github.com
owasp.org
nvd.nist.gov
www.rfc-editor.org
www.cve.org
mitre.org
";

/// Plantilla predeterminada y comentada para reglas personalizadas de usuario (~/.lexishield/rules.toml).
pub const DEFAULT_RULES_TOML: &str = r#"# ==============================================================================
# Reglas Personalizadas de Detección para LexiShield (~/.lexishield/rules.toml)
# ==============================================================================
# Aquí puedes añadir tus propios patrones de expresiones regulares para detectar
# datos sensibles específicos de tu organización sin tener que recompilar el binario.
#
# Estrategias disponibles:
#   - "random_digits": Genera dígitos aleatorios preservando longitud y formato.
#   - "random_hex": Genera caracteres hexadecimales aleatorios.
#   - "random_alphanumeric": Genera caracteres alfanuméricos aleatorios.
#   - "prefix_seq": Prefijo seguido de un identificador numérico aleatorio.
#   - "mask": Enmascara la coincidencia con asteriscos o marcador fijo.
#
# Ejemplos:

[[rules]]
name = "Identificador de Empleado"
pattern = '(?i)\bEMP-\d{4,6}\b'
prefix = "EMP-"
strategy = "random_digits"

[[rules]]
name = "Código de Proyecto Interno"
pattern = '(?i)\bPRJ-[A-Z0-9]{3,6}\b'
prefix = "PRJ-"
strategy = "random_alphanumeric"

[[rules]]
name = "Token de Acceso a Servicios"
pattern = '(?i)\b(ghp|glpat|npm)_[a-zA-Z0-9]{20,}\b'
strategy = "mask"
"#;

/// Plantilla predeterminada y comentada de configuración en formato TOML.
pub const DEFAULT_CONFIG_TOML: &str = r#"# ==============================================================================
# Configuración Global de LexiShield (~/.lexishield/config.toml)
# ==============================================================================

[general]
# Idioma preferido / Display language: "en" | "es"
language = "en"

# Longitud mínima requerida para tokens genéricos no estructurados.
min_token_length = 4

# Exigir límites de palabra (\b) para evitar sustituciones accidentales en subcadenas.
strict_word_boundaries = true

# Preservar claves de JSON sin alterar.
preserve_json_keys = true

# Preservar nombres de etiquetas y atributos XML.
preserve_xml_tags = true

# Preservar cabeceras y nombres de campo en logs estructurados.
preserve_log_headers = true

# Realizar validación sintáctica post-ofuscación (Syntax Linting).
validate_syntax_post_process = true

# Garantizar biyección e inyectividad estricta 1:1 en mapeos.
enforce_injective_mappings = true

# Generar seudónimos sintácticamente válidos con checksums reales (DNI, Tarjetas).
generate_valid_checksums = true

# Tratamiento de cargas codificadas legibles (Base64 / Hex / URL): "reencode" | "expand_clear" | "off"
encoded_payload_mode = "reencode"

# Unir y ordenar automáticamente fragmentos multiparte por índice al expandir en claro
merge_encoded_chunks = false

[vault]
# Nombre o ruta del archivo de bóveda por defecto dentro de ~/.lexishield/
default_vault = "default.lexi"

[ignore]
# Ignorar máscaras de red IPv4 estándar (255.255.255.0, 255.0.0.0, etc.) y default route (0.0.0.0)
ignore_netmasks = true

# Directorios ignorados automáticamente durante el escaneo recursivo
ignored_directories = [
    ".git",
    "node_modules",
    "target",
    ".vagrant",
    ".vagrant.d",
    ".vscode",
    ".idea",
    "vendor",
    "dist",
    "build",
]

# Extensiones de archivos binarios/multimedia ignoradas durante el escaneo
ignored_extensions = [
    "png", "jpg", "jpeg", "gif", "ico", "svg", "webp",
    "pdf", "zip", "tar", "gz", "tgz", "bz2", "7z", "rar", "xz", "zst", "iso", "7zip",
    "exe", "bin", "dll", "so", "dylib", "lock",
    "woff", "woff2", "ttf", "eot", "mp4", "mp3", "avi", "mkv",
]

# Dominios y URLs públicas ignoradas (no se protegen nunca por defecto)
ignored_domains = [
    "thehackernews.com",
    "first.org",
    "apache.org",
    "incibe.es",
    "wazuh.com",
    "github.com",
    "owasp.org",
    "nist.gov",
    "rfc-editor.org",
    "cve.org",
    "mitre.org",
]

[gui]
default_tab = "studio"
show_cli_dock = true
show_token_badges = true # Mostrar insignias y badges coloreados en tokens por defecto
studio_paste_encoded_mode = "clear" # "clear" | "merge" | "reencode"

[gui.tabs]
show_studio = true
show_scanner = true
show_pairs = true
show_vaults = true
show_watch = true

[gui.clipboard]
notification_type = "toast" # "toast" | "visual_flash" | "silent"
auto_clear_enabled = false
auto_clear_seconds = 5

# Orden de prioridad de los detectores estándar incorporados
detector_priority_order = [
    "GuidUuid",
    "WindowsSid",
    "WindowsLogonId",
    "WindowsHexId",
    "SecretKey",
    "FilePath",
    "SpanishDniNie",
    "CreditCard",
    "Email",
    "IPv4",
    "IPv6",
    "DomainFqdn",
    "O365Subject",
    "O365OriginatingServer",
    "AttachmentFileName",
    "Hostname",
    "Telephone",
    "GenericToken",
]

# ==============================================================================
# Reglas personalizadas de detección definidas por el usuario (Custom Rules)
# ==============================================================================
# Estrategias disponibles:
#   - "random_digits": Genera dígitos aleatorios preservando longitud y formato.
#   - "random_hex": Genera caracteres hexadecimales aleatorios.
#   - "random_alphanumeric": Genera caracteres alfanuméricos aleatorios.
#   - "prefix_seq": Prefijo seguido de un identificador numérico aleatorio.
#   - "mask": Enmascara la coincidencia con asteriscos o marcador fijo.
#
# Ejemplos (descomentar y adaptar para activar):
#
# [[custom_rules]]
# name = "Identificador de Empleado"
# pattern = '(?i)\bEMP-\d{4,6}\b'
# prefix = "EMP-"
# strategy = "random_digits"
#
# [[custom_rules]]
# name = "Código de Proyecto Interno"
# pattern = '(?i)\bPRJ-[A-Z0-9]{3,6}\b'
# prefix = "PRJ-"
# strategy = "random_alphanumeric"
#
# [[custom_rules]]
# name = "Token de Acceso de Servicio"
# pattern = '(?i)\b(ghp|glpat|npm)_[a-zA-Z0-9]{20,}\b'
# strategy = "mask"
"#;

/// Configuración general de opciones de procesamiento.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct GeneralConfig {
    #[serde(default = "default_min_token_length")]
    pub min_token_length: usize,
    #[serde(default = "default_true")]
    pub strict_word_boundaries: bool,
    #[serde(default = "default_true")]
    pub preserve_json_keys: bool,
    #[serde(default = "default_true")]
    pub preserve_xml_tags: bool,
    #[serde(default = "default_true")]
    pub preserve_log_headers: bool,
    #[serde(default = "default_true")]
    pub validate_syntax_post_process: bool,
    #[serde(default = "default_true")]
    pub enforce_injective_mappings: bool,
    #[serde(default = "default_true")]
    pub generate_valid_checksums: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub encoded_payload_mode: EncodedPayloadMode,
    #[serde(default)]
    pub merge_encoded_chunks: bool,
}

fn default_language() -> String {
    "en".to_string()
}

fn default_min_token_length() -> usize {
    4
}

fn default_true() -> bool {
    true
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            min_token_length: default_min_token_length(),
            strict_word_boundaries: true,
            preserve_json_keys: true,
            preserve_xml_tags: true,
            preserve_log_headers: true,
            validate_syntax_post_process: true,
            enforce_injective_mappings: true,
            generate_valid_checksums: true,
            language: default_language(),
            encoded_payload_mode: EncodedPayloadMode::Reencode,
            merge_encoded_chunks: false,
        }
    }
}

/// Configuración de bóvedas y persistencia.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultConfig {
    #[serde(default = "default_vault_name")]
    pub default_vault: String,
}

fn default_vault_name() -> String {
    "default.lexi".to_string()
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            default_vault: default_vault_name(),
        }
    }
}

/// Configuración de exclusiones e ignorados durante escaneos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IgnoreConfig {
    #[serde(default = "default_true")]
    pub ignore_netmasks: bool,
    #[serde(default = "default_ignored_directories")]
    pub ignored_directories: Vec<String>,
    #[serde(default = "default_ignored_extensions")]
    pub ignored_extensions: Vec<String>,
    #[serde(default = "default_ignored_domains")]
    pub ignored_domains: Vec<String>,
}

fn default_ignored_directories() -> Vec<String> {
    vec![
        ".git".into(),
        "node_modules".into(),
        "target".into(),
        ".vagrant".into(),
        ".vagrant.d".into(),
        ".vscode".into(),
        ".idea".into(),
        "vendor".into(),
        "dist".into(),
        "build".into(),
    ]
}

fn default_ignored_extensions() -> Vec<String> {
    vec![
        "png".into(),
        "jpg".into(),
        "jpeg".into(),
        "gif".into(),
        "ico".into(),
        "svg".into(),
        "webp".into(),
        "pdf".into(),
        "zip".into(),
        "tar".into(),
        "gz".into(),
        "tgz".into(),
        "bz2".into(),
        "7z".into(),
        "rar".into(),
        "xz".into(),
        "zst".into(),
        "iso".into(),
        "7zip".into(),
        "exe".into(),
        "bin".into(),
        "dll".into(),
        "so".into(),
        "dylib".into(),
        "lock".into(),
        "woff".into(),
        "woff2".into(),
        "ttf".into(),
        "eot".into(),
        "mp4".into(),
        "mp3".into(),
        "avi".into(),
        "mkv".into(),
    ]
}

fn default_ignored_domains() -> Vec<String> {
    vec![
        "thehackernews.com".into(),
        "first.org".into(),
        "apache.org".into(),
        "incibe.es".into(),
        "wazuh.com".into(),
        "github.com".into(),
        "owasp.org".into(),
        "nist.gov".into(),
        "rfc-editor.org".into(),
        "cve.org".into(),
        "mitre.org".into(),
    ]
}

impl Default for IgnoreConfig {
    fn default() -> Self {
        Self {
            ignore_netmasks: true,
            ignored_directories: default_ignored_directories(),
            ignored_extensions: default_ignored_extensions(),
            ignored_domains: default_ignored_domains(),
        }
    }
}

/// Configuración de visibilidad de pestañas de la interfaz gráfica.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuiTabsConfig {
    #[serde(default = "default_true")]
    pub show_studio: bool,
    #[serde(default = "default_true")]
    pub show_scanner: bool,
    #[serde(default = "default_true")]
    pub show_pairs: bool,
    #[serde(default = "default_true")]
    pub show_vaults: bool,
    #[serde(default = "default_true")]
    pub show_watch: bool,
}

impl Default for GuiTabsConfig {
    fn default() -> Self {
        Self {
            show_studio: true,
            show_scanner: true,
            show_pairs: true,
            show_vaults: true,
            show_watch: true,
        }
    }
}

/// Configuración de comportamiento del portapapeles y notificaciones.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuiClipboardConfig {
    #[serde(default = "default_notification_type")]
    pub notification_type: String, // "toast" | "visual_flash" | "silent"
    #[serde(default)]
    pub auto_clear_enabled: bool,
    #[serde(default = "default_auto_clear_seconds")]
    pub auto_clear_seconds: u64,
}

fn default_notification_type() -> String {
    "toast".to_string()
}

fn default_auto_clear_seconds() -> u64 {
    5
}

impl Default for GuiClipboardConfig {
    fn default() -> Self {
        Self {
            notification_type: default_notification_type(),
            auto_clear_enabled: false,
            auto_clear_seconds: default_auto_clear_seconds(),
        }
    }
}

/// Configuración de la interfaz gráfica y ergonomía de usuario.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct GuiConfig {
    #[serde(default = "default_default_tab")]
    pub default_tab: String,
    #[serde(default = "default_true")]
    pub show_cli_dock: bool,
    #[serde(default)]
    pub tabs: GuiTabsConfig,
    #[serde(default)]
    pub clipboard: GuiClipboardConfig,
    #[serde(default = "default_file_selection_mode")]
    pub file_selection_mode: String,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default = "default_close_action")]
    pub close_action: String,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default = "default_output_suffix")]
    pub output_suffix: String,
    #[serde(default = "default_font_size")]
    pub font_size: String,
    #[serde(default)]
    pub privacy_blur: bool,
    #[serde(default = "default_true")]
    pub show_token_badges: bool,
    #[serde(default)]
    pub auto_lock_minutes: u32,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_studio_paste_encoded_mode")]
    pub studio_paste_encoded_mode: String,
}

fn default_default_tab() -> String {
    "studio".to_string()
}

fn default_file_selection_mode() -> String {
    "ambos".to_string()
}

fn default_close_action() -> String {
    "tray".to_string()
}

fn default_output_suffix() -> String {
    ".protegido".to_string()
}

fn default_font_size() -> String {
    "medium".to_string()
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_accent_color() -> String {
    "cyan".to_string()
}

fn default_studio_paste_encoded_mode() -> String {
    "clear".to_string()
}

impl GuiConfig {
    /// Devuelve el modo de selección asegurando que al menos una opción esté siempre activa ("ambos", "arrastrar" o "botones").
    pub fn validated_file_selection_mode(&self) -> &str {
        match self.file_selection_mode.as_str() {
            "arrastrar" => "arrastrar",
            "botones" => "botones",
            _ => "ambos",
        }
    }

    /// Resuelve la acción al pulsar [X] ("tray", "taskbar" o "close"), manteniendo compatibilidad con configuraciones previas basadas en `close_to_tray`.
    pub fn resolved_close_action(&self) -> &str {
        match self.close_action.as_str() {
            "taskbar" => "taskbar",
            "close" => "close",
            "tray" => "tray",
            _ => {
                if self.close_to_tray {
                    "tray"
                } else {
                    "close"
                }
            }
        }
    }
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            default_tab: default_default_tab(),
            show_cli_dock: true,
            tabs: GuiTabsConfig::default(),
            clipboard: GuiClipboardConfig::default(),
            file_selection_mode: default_file_selection_mode(),
            close_to_tray: true,
            close_action: default_close_action(),
            minimize_to_tray: false,
            output_suffix: default_output_suffix(),
            font_size: default_font_size(),
            privacy_blur: false,
            show_token_badges: true,
            auto_lock_minutes: 0,
            theme: default_theme(),
            accent_color: default_accent_color(),
            studio_paste_encoded_mode: default_studio_paste_encoded_mode(),
        }
    }
}

fn default_priority_order() -> Vec<DetectorType> {
    vec![
        // 1. Identificadores rígidos, secretos y rutas de sistema (máxima especificidad)
        DetectorType::GuidUuid,
        DetectorType::WindowsSid,
        DetectorType::WindowsLogonId,
        DetectorType::WindowsHexId,
        DetectorType::SecretKey,
        DetectorType::FilePath,
        DetectorType::SpanishDniNie,
        DetectorType::CreditCard,
        // 2. Red y comunicaciones
        DetectorType::Email,
        DetectorType::IPv4,
        DetectorType::IPv6,
        DetectorType::DomainFqdn,
        // 3. Específicos de registros y servicios
        DetectorType::O365Subject,
        DetectorType::O365OriginatingServer,
        DetectorType::AttachmentFileName,
        DetectorType::Hostname,
        // 4. Genéricos y numéricos
        DetectorType::Telephone,
        DetectorType::GenericToken,
    ]
}

/// Configuración de detección contextual por clave en logs (KVP), XML y YAML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextualKeysConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,

    #[serde(default = "default_identity_keys")]
    pub identity_keys: Vec<String>,

    #[serde(default = "default_secret_keys")]
    pub secret_keys: Vec<String>,

    #[serde(default = "default_infra_keys")]
    pub infra_keys: Vec<String>,

    #[serde(default = "default_org_keys")]
    pub org_keys: Vec<String>,

    #[serde(default = "default_ignored_kv_values")]
    pub ignored_values: Vec<String>,
}

fn default_identity_keys() -> Vec<String> {
    [
        "user",
        "username",
        "user_name",
        "userid",
        "user_id",
        "login",
        "uid",
        "account",
        "owner",
        "author",
        "suser",
        "duser",
        "targetusername",
        "subjectusername",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_secret_keys() -> Vec<String> {
    [
        "password",
        "passwd",
        "pwd",
        "pass",
        "secret",
        "token",
        "apikey",
        "api_key",
        "api_token",
        "auth_token",
        "access_token",
        "client_secret",
        "sig",
        "bearer",
        "credential",
        "private_key",
        "db_pass",
        "db_password",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_infra_keys() -> Vec<String> {
    [
        "host",
        "hostname",
        "server",
        "computer",
        "workstation",
        "node",
        "domain",
        "fqdn",
        "db_host",
        "database",
        "schema",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_org_keys() -> Vec<String> {
    [
        "client",
        "customer",
        "tenant",
        "org",
        "organization",
        "company",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_ignored_kv_values() -> Vec<String> {
    [
        "root",
        "system",
        "nobody",
        "anonymous",
        "guest",
        "localhost",
        "nt authority",
        "builtin",
        "workgroup",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

impl Default for ContextualKeysConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            identity_keys: default_identity_keys(),
            secret_keys: default_secret_keys(),
            infra_keys: default_infra_keys(),
            org_keys: default_org_keys(),
            ignored_values: default_ignored_kv_values(),
        }
    }
}

/// Configuración global del motor LexiShield.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LexiConfig {
    #[serde(default)]
    pub general: GeneralConfig,

    #[serde(default)]
    pub vault: VaultConfig,

    #[serde(default)]
    pub ignore: IgnoreConfig,

    #[serde(default)]
    pub gui: GuiConfig,

    #[serde(default)]
    pub contextual_keys: ContextualKeysConfig,

    #[serde(default = "default_priority_order")]
    pub detector_priority_order: Vec<DetectorType>,

    #[serde(default)]
    pub custom_rules: Vec<CustomRule>,
}

impl Default for LexiConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            vault: VaultConfig::default(),
            ignore: IgnoreConfig::default(),
            gui: GuiConfig::default(),
            contextual_keys: ContextualKeysConfig::default(),
            detector_priority_order: default_priority_order(),
            custom_rules: Vec::new(),
        }
    }
}

impl LexiConfig {
    // Métodos de conveniencia para mantener compatibilidad con accesos directos
    pub fn min_token_length(&self) -> usize {
        self.general.min_token_length
    }
    pub fn strict_word_boundaries(&self) -> bool {
        self.general.strict_word_boundaries
    }
    pub fn preserve_json_keys(&self) -> bool {
        self.general.preserve_json_keys
    }
    pub fn preserve_xml_tags(&self) -> bool {
        self.general.preserve_xml_tags
    }
    pub fn preserve_log_headers(&self) -> bool {
        self.general.preserve_log_headers
    }
    pub fn validate_syntax_post_process(&self) -> bool {
        self.general.validate_syntax_post_process
    }
    pub fn enforce_injective_mappings(&self) -> bool {
        self.general.enforce_injective_mappings
    }
    pub fn generate_valid_checksums(&self) -> bool {
        self.general.generate_valid_checksums
    }
}

/// Obtiene el nombre de usuario de la cuenta local del sistema operativo actual.
#[must_use]
pub fn get_system_username() -> Option<String> {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|u| {
            let trimmed = u.trim();
            trimmed.len() >= 3 && trimmed != "root" && trimmed != "SYSTEM"
        })
}

/// Obtiene el directorio de configuración del usuario (~/.lexishield).
pub fn get_user_config_dir() -> Result<PathBuf, ObfuscationError> {
    let home = dirs::home_dir().ok_or_else(|| {
        ObfuscationError::ConfigError("No se pudo resolver el directorio HOME del usuario".into())
    })?;
    Ok(home.join(USER_CONFIG_DIR_NAME))
}

/// Establece permisos restrictivos 0700 (solo propietario) en directorios Unix.
#[cfg(unix)]
pub(crate) fn set_restrictive_dir_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
pub(crate) fn set_restrictive_dir_permissions(_path: &Path) {}

/// Establece permisos restrictivos 0600 (solo propietario lectura/escritura) en ficheros Unix.
#[cfg(unix)]
pub(crate) fn set_restrictive_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
pub(crate) fn set_restrictive_file_permissions(_path: &Path) {}

/// Obtiene la ruta del fichero de bóveda por defecto a partir de la configuración.
pub fn get_default_vault_path() -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    if !config_dir.exists() {
        fs::create_dir_all(&config_dir).map_err(|e| {
            ObfuscationError::ConfigError(format!(
                "Error al crear directorio de configuración {}: {}",
                config_dir.display(),
                e
            ))
        })?;
        set_restrictive_dir_permissions(&config_dir);
    }
    Ok(config_dir.join("default.lexi"))
}

/// Obtiene la ruta del archivo de configuración del usuario (~/.lexishield/config.toml).
pub fn get_user_config_path() -> Result<PathBuf, ObfuscationError> {
    let dir = get_user_config_dir()?;
    Ok(dir.join(CONFIG_FILE_NAME))
}

/// Obtiene la ruta del archivo de reglas personalizadas del usuario (~/.lexishield/rules.toml).
pub fn get_user_rules_path() -> Result<PathBuf, ObfuscationError> {
    let dir = get_user_config_dir()?;
    Ok(dir.join(RULES_FILE_NAME))
}

/// Obtiene la ruta del archivo de URLs/dominios excluidos del usuario (~/.lexishield/ignored_domains.txt).
pub fn get_user_ignored_domains_path() -> Result<PathBuf, ObfuscationError> {
    let dir = get_user_config_dir()?;
    Ok(dir.join(IGNORED_DOMAINS_FILE_NAME))
}

/// Normaliza una URL o dominio eliminando esquemas de protocolo (http/https), rutas, puertos y espacios.
#[must_use]
pub fn normalize_domain_or_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    // Quitar protocolo si está presente
    let without_proto = if let Some(idx) = trimmed.find("://") {
        &trimmed[idx + 3..]
    } else {
        trimmed
    };

    // Tomar solo la parte del host (antes de '/', '?', '#')
    let host_part = without_proto
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_proto);

    // Quitar puerto si existe (e.g. host:8080)
    let domain = if let Some(idx) = host_part.find(':') {
        &host_part[..idx]
    } else {
        host_part
    };

    let domain_clean = domain.trim().trim_end_matches('.').to_lowercase();
    if domain_clean.is_empty() || !domain_clean.contains('.') {
        None
    } else {
        Some(domain_clean)
    }
}

/// Carga una lista de dominios y URLs a ignorar desde un archivo de texto plano (~/.lexishield/ignored_domains.txt).
pub fn load_ignored_domains_from_file(path: &Path) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };

    let mut domains = Vec::new();
    for line in content.lines() {
        if let Some(normalized) = normalize_domain_or_url(line)
            && !domains.contains(&normalized)
        {
            domains.push(normalized);
        }
    }
    domains
}

/// Guarda la lista de URLs y dominios ignorados en el archivo del usuario (~/.lexishield/ignored_domains.txt).
pub fn save_ignored_domains_to_file(domains: &[String]) -> Result<(), ObfuscationError> {
    let path = get_user_ignored_domains_path()?;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let mut content = String::from(
        "# ==============================================================================\n\
         # URLs y Dominios Excluidos de Protección (~/.lexishield/ignored_domains.txt)\n\
         # ==============================================================================\n\
         # Los dominios o URLs listados a continuación no serán ofuscados por LexiShield.\n\
         # Añade un dominio o URL por línea. Las líneas que empiezan por '#' son comentarios.\n\
         # ==============================================================================\n\n",
    );

    let mut sorted_domains = Vec::new();
    for d in domains {
        if let Some(norm) = normalize_domain_or_url(d)
            && !sorted_domains.contains(&norm)
        {
            sorted_domains.push(norm);
        }
    }
    sorted_domains.sort();

    for d in sorted_domains {
        content.push_str(&d);
        content.push('\n');
    }

    fs::write(&path, content).map_err(ObfuscationError::IoError)?;
    log::info!(
        "Lista de URLs/dominios excluidos guardada correctamente en {}",
        path.display()
    );
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RulesContainer {
    #[serde(default, alias = "rules")]
    pub custom_rules: Vec<CustomRule>,
}

/// Carga reglas personalizadas desde un archivo TOML arbitrario.
pub fn load_rules_from_file(path: &Path) -> Vec<CustomRule> {
    if !path.exists() {
        return Vec::new();
    }
    match fs::read_to_string(path) {
        Ok(content) => {
            if let Ok(container) = toml::from_str::<RulesContainer>(&content)
                && !container.custom_rules.is_empty()
            {
                return container.custom_rules;
            }
            if let Ok(direct_list) = toml::from_str::<Vec<CustomRule>>(&content) {
                return direct_list;
            }
            log::warn!(
                "No se pudieron interpretar las reglas personalizadas de {}",
                path.display()
            );
            Vec::new()
        }
        Err(e) => {
            log::warn!("Error al leer archivo de reglas {}: {}", path.display(), e);
            Vec::new()
        }
    }
}

/// Restablece la configuración predeterminada creando o sobreescribiendo ~/.lexishield/config.toml.
pub fn reset_config() -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    if !config_dir.exists() {
        fs::create_dir_all(&config_dir).map_err(|e| {
            ObfuscationError::ConfigError(format!(
                "Error al crear directorio de configuración {}: {}",
                config_dir.display(),
                e
            ))
        })?;
    }

    let config_path = config_dir.join(CONFIG_FILE_NAME);
    fs::write(&config_path, DEFAULT_CONFIG_TOML).map_err(|e| {
        ObfuscationError::ConfigError(format!(
            "Error al restaurar archivo {}: {}",
            config_path.display(),
            e
        ))
    })?;

    let rules_path = config_dir.join(RULES_FILE_NAME);
    let _ = fs::write(&rules_path, DEFAULT_RULES_TOML);

    let ignored_domains_path = config_dir.join(IGNORED_DOMAINS_FILE_NAME);
    let _ = fs::write(&ignored_domains_path, DEFAULT_IGNORED_DOMAINS_TXT);

    log::info!(
        "Configuración y reglas restauradas a valores por defecto en: {}",
        config_path.display()
    );
    Ok(config_path)
}

/// Inicializa el directorio y archivos de configuración en el perfil del usuario.
///
/// Cumple la regla universal: Si los archivos no existen, los crea con las plantillas
/// predeterminadas. Si ya existen, NO los sobrescribe para respetar los datos del usuario.
pub fn ensure_user_config_initialized() -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    if !config_dir.exists() {
        fs::create_dir_all(&config_dir).map_err(|e| {
            ObfuscationError::ConfigError(format!(
                "Error al crear directorio de configuración {}: {}",
                config_dir.display(),
                e
            ))
        })?;
        set_restrictive_dir_permissions(&config_dir);
        log::info!("Directorio de usuario creado en: {}", config_dir.display());
    }

    let config_path = config_dir.join(CONFIG_FILE_NAME);
    if !config_path.exists() {
        fs::write(&config_path, DEFAULT_CONFIG_TOML).map_err(|e| {
            ObfuscationError::ConfigError(format!(
                "Error escribiendo {}: {}",
                config_path.display(),
                e
            ))
        })?;
        set_restrictive_file_permissions(&config_path);
        log::info!(
            "Plantilla de configuración TOML creada en {}",
            config_path.display()
        );
    }

    let rules_path = config_dir.join(RULES_FILE_NAME);
    if !rules_path.exists() {
        if fs::write(&rules_path, DEFAULT_RULES_TOML).is_ok() {
            set_restrictive_file_permissions(&rules_path);
        }
        log::info!(
            "Plantilla de reglas personalizadas creada en {}",
            rules_path.display()
        );
    }

    let ignored_domains_path = config_dir.join(IGNORED_DOMAINS_FILE_NAME);
    if !ignored_domains_path.exists() {
        if fs::write(&ignored_domains_path, DEFAULT_IGNORED_DOMAINS_TXT).is_ok() {
            set_restrictive_file_permissions(&ignored_domains_path);
        }
        log::info!(
            "Plantilla de dominios ignorados creada en {}",
            ignored_domains_path.display()
        );
    }

    Ok(config_path)
}

/// Carga la configuración del usuario y combina reglas dinámicas adicionales.
pub fn load_config_with_rules(
    custom_config: Option<&Path>,
    custom_rules: Option<&Path>,
) -> LexiConfig {
    let mut cfg = match custom_config {
        Some(p) => match fs::read_to_string(p) {
            Ok(data) => match toml::from_str::<LexiConfig>(&data) {
                Ok(c) => c,
                Err(e) => {
                    log::warn!(
                        "Error al parsear archivo TOML {} ({}); usando valores por defecto",
                        p.display(),
                        e
                    );
                    LexiConfig::default()
                }
            },
            Err(e) => {
                log::warn!(
                    "Error al leer {} ({}); usando valores por defecto",
                    p.display(),
                    e
                );
                LexiConfig::default()
            }
        },
        None => match ensure_user_config_initialized() {
            Ok(p) => match fs::read_to_string(&p) {
                Ok(data) => match toml::from_str::<LexiConfig>(&data) {
                    Ok(c) => c,
                    Err(e) => {
                        log::warn!(
                            "Error al parsear archivo TOML {} ({}); usando valores por defecto",
                            p.display(),
                            e
                        );
                        LexiConfig::default()
                    }
                },
                Err(e) => {
                    log::warn!(
                        "Error al leer {} ({}); usando valores por defecto",
                        p.display(),
                        e
                    );
                    LexiConfig::default()
                }
            },
            Err(err) => {
                log::warn!(
                    "No se pudo inicializar config de usuario ({err}); usando valores por defecto"
                );
                LexiConfig::default()
            }
        },
    };

    // Cargar reglas dinámicas adicionales desde rules.toml o ruta indicada
    let rules_to_load = match custom_rules {
        Some(p) => Some(p.to_path_buf()),
        None => get_user_rules_path().ok(),
    };

    if let Some(r_path) = rules_to_load
        && r_path.exists()
    {
        let external_rules = load_rules_from_file(&r_path);
        if !external_rules.is_empty() {
            log::info!(
                "Cargadas {} reglas personalizadas desde {}",
                external_rules.len(),
                r_path.display()
            );
            for r in external_rules {
                if !cfg
                    .custom_rules
                    .iter()
                    .any(|existing| existing.name == r.name)
                {
                    cfg.custom_rules.push(r);
                }
            }
        }
    }

    // Garantizar migración segura de nuevos detectores estándar en config.toml preexistentes
    for required_det in [DetectorType::SecretKey, DetectorType::FilePath] {
        if !cfg.detector_priority_order.contains(&required_det) {
            let insert_pos = cfg
                .detector_priority_order
                .iter()
                .position(|d| matches!(d, DetectorType::SpanishDniNie | DetectorType::IPv4))
                .unwrap_or(cfg.detector_priority_order.len());
            cfg.detector_priority_order.insert(insert_pos, required_det);
        }
    }

    // Cargar dominios ignorados desde ~/.lexishield/ignored_domains.txt y fusionar con config.toml
    if let Ok(ignored_path) = get_user_ignored_domains_path()
        && ignored_path.exists()
    {
        let extra_domains = load_ignored_domains_from_file(&ignored_path);
        for d in extra_domains {
            if !cfg.ignore.ignored_domains.contains(&d) {
                cfg.ignore.ignored_domains.push(d);
            }
        }
    }

    cfg
}

/// Carga la configuración del usuario desde disco o devuelve la predeterminada en caso de fallo.
pub fn load_config(custom_path: Option<&Path>) -> LexiConfig {
    load_config_with_rules(custom_path, None)
}

/// Guarda la configuración actualizada en ~/.lexishield/config.toml.
pub fn save_user_config(config: &LexiConfig) -> Result<(), ObfuscationError> {
    let path = get_user_config_path()?;
    let toml_str = toml::to_string_pretty(config).map_err(|e| {
        ObfuscationError::ConfigError(format!("Error serializando configuración TOML: {e}"))
    })?;
    fs::write(&path, toml_str)?;
    set_restrictive_file_permissions(&path);
    log::info!("Configuración guardada con éxito en: {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_domain_or_url() {
        assert_eq!(
            normalize_domain_or_url("thehackernews.com"),
            Some("thehackernews.com".to_string())
        );
        assert_eq!(
            normalize_domain_or_url("https://www.first.org/cvss/v4.0"),
            Some("www.first.org".to_string())
        );
        assert_eq!(
            normalize_domain_or_url("http://httpd.apache.org:8080/docs/"),
            Some("httpd.apache.org".to_string())
        );
        assert_eq!(
            normalize_domain_or_url("  www.incibe.es/  "),
            Some("www.incibe.es".to_string())
        );
        assert_eq!(normalize_domain_or_url("# comentario"), None);
        assert_eq!(normalize_domain_or_url("   "), None);
        assert_eq!(normalize_domain_or_url("sin_punto"), None);
    }

    #[test]
    fn test_load_ignored_domains_from_file() {
        let temp_dir = std::env::temp_dir();
        let file_path = temp_dir.join("test_ignored_domains_load.txt");
        let content = r"
# Lista de dominios
thehackernews.com
www.first.org
https://httpd.apache.org/download
# Otro comentario
www.incibe.es
";
        std::fs::write(&file_path, content).unwrap();
        let domains = load_ignored_domains_from_file(&file_path);
        let _ = std::fs::remove_file(&file_path);

        assert!(domains.contains(&"thehackernews.com".to_string()));
        assert!(domains.contains(&"www.first.org".to_string()));
        assert!(domains.contains(&"httpd.apache.org".to_string()));
        assert!(domains.contains(&"www.incibe.es".to_string()));
        assert_eq!(domains.len(), 4);
    }
}
