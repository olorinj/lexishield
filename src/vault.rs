//! Módulo de gestión y administración de archivos de bóvedas .lexi.

use crate::config::{get_user_config_dir, set_restrictive_file_permissions};
use crate::crypto::{is_encrypted_vault, load_mappings_auto, save_mappings_auto};
use crate::models::{ObfuscationError, VaultFileInfo};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Formatea un tamaño en bytes a una representación legible (B, KB, MB).
#[allow(clippy::cast_precision_loss)]
fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;

    if bytes >= MB {
        format!("{:.2} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// Valida y resuelve de forma segura la ruta de una bóveda dentro de `config_dir`.
/// Rechaza separadores de ruta, `..`, caracteres de control, nombres vacíos o rutas absolutas (A01:2025).
pub fn resolve_vault_path(config_dir: &Path, name: &str) -> Result<PathBuf, ObfuscationError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed.starts_with('.')
        || trimmed.contains('\0')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(ObfuscationError::ConfigError(
            "Nombre de bóveda inválido: no se permiten rutas ni caracteres de recorrido."
                .to_string(),
        ));
    }

    let clean_name = normalize_vault_name(trimmed);
    let candidate = Path::new(&clean_name);
    let mut components = candidate.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(ObfuscationError::ConfigError(
                "Nombre de bóveda inválido: debe ser un nombre de fichero simple.".to_string(),
            ));
        }
    }

    let resolved = config_dir.join(&clean_name);
    if resolved.parent() != Some(config_dir) {
        return Err(ObfuscationError::ConfigError(
            "Acceso denegado: la bóveda debe residir dentro del directorio de configuración."
                .to_string(),
        ));
    }
    Ok(resolved)
}

/// Normaliza el nombre de una bóveda asegurando la extensión .lexi.
pub fn normalize_vault_name(name: &str) -> String {
    let trimmed = name.trim();
    if std::path::Path::new(trimmed)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lexi"))
    {
        trimmed.to_string()
    } else {
        format!("{trimmed}.lexi")
    }
}

/// Lista todas las bóvedas presentes en el directorio de usuario ~/.lexishield/.
pub fn list_vaults() -> Result<Vec<VaultFileInfo>, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    if !config_dir.exists() {
        return Ok(Vec::new());
    }

    let mut list = Vec::new();
    let entries = fs::read_dir(&config_dir).map_err(ObfuscationError::IoError)?;

    for entry in entries.flatten() {
        let path = entry.path();
        let is_lexi = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lexi"));

        if path.is_file() && is_lexi {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();

            let meta = fs::metadata(&path).ok();
            let size_bytes = meta.as_ref().map_or(0, std::fs::Metadata::len);
            let size_formatted = format_size(size_bytes);

            let is_encrypted = fs::read(&path).is_ok_and(|b| is_encrypted_vault(&b));

            let last_modified = meta
                .and_then(|m| m.modified().ok())
                .map(chrono_free_display);

            let bak_path = PathBuf::from(format!("{}.bak", path.display()));
            let has_backup = bak_path.exists() && bak_path.is_file();

            list.push(VaultFileInfo {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes,
                size_formatted,
                is_encrypted,
                last_modified,
                has_backup,
            });
        }
    }

    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

/// Helper para formatear SystemTime a cadena ISO simple sin dependencias externas pesadas.
fn chrono_free_display(time: std::time::SystemTime) -> String {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(dur) => {
            let secs = dur.as_secs();
            // Formato aproximado o timestamp
            let days = secs / 86400;
            let rem = secs % 86400;
            let hours = rem / 3600;
            let mins = (rem % 3600) / 60;
            format!("D+{days} {hours:02}:{mins:02} UTC")
        }
        Err(_) => "N/A".to_string(),
    }
}

/// Crea una nueva bóveda vacía cifrada obligatoriamente con contraseña.
pub fn create_vault(name: &str, password: Option<&str>) -> Result<PathBuf, ObfuscationError> {
    let pwd = match password {
        Some(p) if !p.trim().is_empty() => p.trim(),
        _ => {
            return Err(ObfuscationError::CryptoError(
                "Es obligatorio proporcionar una contraseña para crear y proteger la bóveda."
                    .to_string(),
            ));
        }
    };

    let config_dir = get_user_config_dir()?;
    let target_path = resolve_vault_path(&config_dir, name)?;
    let clean_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name);

    if target_path.exists() {
        return Err(ObfuscationError::ConfigError(format!(
            "La bóveda '{clean_name}' ya existe en {}",
            config_dir.display()
        )));
    }

    save_mappings_auto(&target_path, &[], Some(pwd))?;
    Ok(target_path)
}

/// Renombra una bóveda existente.
pub fn rename_vault(old_name: &str, new_name: &str) -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let old_path = resolve_vault_path(&config_dir, old_name)?;
    let new_path = resolve_vault_path(&config_dir, new_name)?;
    let clean_old = old_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(old_name);
    let clean_new = new_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(new_name);

    if !old_path.exists() {
        return Err(ObfuscationError::ConfigError(format!(
            "La bóveda de origen '{clean_old}' no existe"
        )));
    }

    if new_path.exists() {
        return Err(ObfuscationError::ConfigError(format!(
            "Ya existe una bóveda con el nombre '{clean_new}'"
        )));
    }

    fs::rename(&old_path, &new_path).map_err(ObfuscationError::IoError)?;
    Ok(new_path)
}

/// Elimina permanentemente un archivo de bóveda.
pub fn delete_vault(name: &str) -> Result<(), ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let target_path = resolve_vault_path(&config_dir, name)?;
    let clean_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name);

    if !target_path.exists() {
        return Err(ObfuscationError::ConfigError(format!(
            "La bóveda '{clean_name}' no existe"
        )));
    }

    fs::remove_file(&target_path).map_err(ObfuscationError::IoError)?;
    Ok(())
}

/// Exporta una bóveda copiando el archivo a una ruta de destino.
pub fn export_vault(name: &str, dest_path: &Path) -> Result<(), ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let src_path = resolve_vault_path(&config_dir, name)?;
    let clean_name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name)
        .to_string();

    if !src_path.exists() {
        return Err(ObfuscationError::ConfigError(format!(
            "La bóveda de origen '{clean_name}' no existe"
        )));
    }

    let final_dest = if dest_path.is_dir() {
        dest_path.join(&clean_name)
    } else {
        dest_path.to_path_buf()
    };

    fs::copy(&src_path, &final_dest).map_err(ObfuscationError::IoError)?;
    Ok(())
}

/// Importa un archivo de bóveda externo al directorio ~/.lexishield/.
pub fn import_vault(
    src_path: &Path,
    target_name: Option<&str>,
) -> Result<PathBuf, ObfuscationError> {
    if !src_path.exists() || !src_path.is_file() {
        return Err(ObfuscationError::ConfigError(format!(
            "El archivo a importar no existe: {}",
            src_path.display()
        )));
    }

    let config_dir = get_user_config_dir()?;
    let raw_name = if let Some(n) = target_name {
        n.to_string()
    } else {
        src_path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("imported.lexi")
            .to_string()
    };

    let target_path = resolve_vault_path(&config_dir, &raw_name)?;
    fs::copy(src_path, &target_path).map_err(ObfuscationError::IoError)?;
    set_restrictive_file_permissions(&target_path);
    Ok(target_path)
}

/// Restaura una bóveda desde su última copia de seguridad automática (.bak).
pub fn restore_vault_backup(name: &str) -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let target_path = resolve_vault_path(&config_dir, name)?;
    let vault_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name);
    let bak_path = PathBuf::from(format!("{}.bak", target_path.display()));

    if !bak_path.exists() || !bak_path.is_file() {
        return Err(ObfuscationError::ConfigError(format!(
            "No existe ninguna copia de seguridad previa (.bak) para la bóveda '{vault_name}'."
        )));
    }

    // Copiar .bak sobre la bóveda principal
    fs::copy(&bak_path, &target_path).map_err(ObfuscationError::IoError)?;
    set_restrictive_file_permissions(&target_path);
    log::info!(
        "Bóveda '{}' restaurada exitosamente desde su copia previa: {}",
        vault_name,
        bak_path.display()
    );
    Ok(target_path)
}

/// Comprueba si existe una copia de seguridad (.bak) para la bóveda indicada.
pub fn has_vault_backup(name: &str) -> Result<bool, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let target_path = resolve_vault_path(&config_dir, name)?;
    let bak_path = PathBuf::from(format!("{}.bak", target_path.display()));
    Ok(bak_path.exists() && bak_path.is_file())
}

/// Establece o cambia la contraseña de una bóveda en la ruta indicada.
///
/// - Si la bóveda no está cifrada, `current_password` puede ser `None`.
/// - Si la bóveda ya está cifrada, `current_password` debe ser válida para descifrarla.
/// - `new_password` siempre debe ser no vacía.
pub fn change_vault_password_at_path(
    target_path: &Path,
    current_password: Option<&str>,
    new_password: &str,
) -> Result<PathBuf, ObfuscationError> {
    let clean_new = new_password.trim();
    if clean_new.is_empty() {
        return Err(ObfuscationError::CryptoError(
            "La nueva contraseña no puede estar vacía.".to_string(),
        ));
    }

    if !target_path.exists() || !target_path.is_file() {
        return Err(ObfuscationError::ConfigError(format!(
            "La bóveda '{}' no existe.",
            target_path.display()
        )));
    }

    let raw_bytes = fs::read(target_path).map_err(ObfuscationError::IoError)?;
    let encrypted = is_encrypted_vault(&raw_bytes);
    let mappings = if encrypted {
        let curr = match current_password {
            Some(p) if !p.trim().is_empty() => p.trim(),
            _ => {
                return Err(ObfuscationError::CryptoError(
                    "Debes indicar la contraseña actual para cambiarla.".to_string(),
                ));
            }
        };
        load_mappings_auto(target_path, Some(curr))?
    } else {
        load_mappings_auto(target_path, None)?
    };

    save_mappings_auto(target_path, &mappings, Some(clean_new))?;
    Ok(target_path.to_path_buf())
}

/// Establece o cambia la contraseña de una bóveda por nombre en `~/.lexishield/`.
pub fn change_vault_password(
    name: &str,
    current_password: Option<&str>,
    new_password: &str,
) -> Result<PathBuf, ObfuscationError> {
    let config_dir = get_user_config_dir()?;
    let target_path = resolve_vault_path(&config_dir, name)?;
    change_vault_password_at_path(&target_path, current_password, new_password)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DetectorType, Mapping};

    fn unique_temp_vault(label: &str) -> PathBuf {
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("lexishield_test_{label}_{pid}_{nanos}.lexi"))
    }

    #[test]
    fn test_set_password_on_unencrypted_vault() {
        let vault_path = unique_temp_vault("plain");
        let sample = vec![Mapping {
            original: "alice@example.com".to_string(),
            pseudonym: "user_01@domain.test".to_string(),
            detector_type: DetectorType::Email,
            omitted: false,
        }];

        save_mappings_auto(&vault_path, &sample, None).unwrap();
        assert!(!is_encrypted_vault(&fs::read(&vault_path).unwrap()));

        change_vault_password_at_path(&vault_path, None, "new_secret_123").unwrap();
        assert!(is_encrypted_vault(&fs::read(&vault_path).unwrap()));

        assert!(load_mappings_auto(&vault_path, None).is_err());
        let loaded = load_mappings_auto(&vault_path, Some("new_secret_123")).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].original, "alice@example.com");

        let _ = fs::remove_file(&vault_path);
        let _ = fs::remove_file(format!("{}.bak", vault_path.display()));
    }

    #[test]
    fn test_change_password_on_encrypted_vault() {
        let vault_path = unique_temp_vault("secret");
        let sample = vec![Mapping {
            original: "10.0.0.42".to_string(),
            pseudonym: "198.51.100.1".to_string(),
            detector_type: DetectorType::IPv4,
            omitted: false,
        }];

        save_mappings_auto(&vault_path, &sample, Some("old_pass")).unwrap();
        assert!(is_encrypted_vault(&fs::read(&vault_path).unwrap()));

        // Wrong current password must fail
        assert!(change_vault_password_at_path(&vault_path, Some("wrong"), "next_pass").is_err());
        // Missing current password must fail
        assert!(change_vault_password_at_path(&vault_path, None, "next_pass").is_err());
        // Empty new password must fail
        assert!(change_vault_password_at_path(&vault_path, Some("old_pass"), "   ").is_err());

        // Valid change must succeed
        change_vault_password_at_path(&vault_path, Some("old_pass"), "next_pass").unwrap();
        assert!(load_mappings_auto(&vault_path, Some("old_pass")).is_err());
        let loaded = load_mappings_auto(&vault_path, Some("next_pass")).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].pseudonym, "198.51.100.1");

        let _ = fs::remove_file(&vault_path);
        let _ = fs::remove_file(format!("{}.bak", vault_path.display()));
    }

    #[test]
    fn test_resolve_vault_path_rejects_traversal() {
        let base = Path::new("/tmp/fake_lexishield_dir");
        for bad in [
            "",
            "   ",
            "../evil",
            "..\\evil",
            "/etc/passwd",
            "sub/dir.lexi",
            "sub\\dir.lexi",
            "bad\0name",
            "bad\nname",
            "..",
            ".",
        ] {
            assert!(
                resolve_vault_path(base, bad).is_err(),
                "Expected traversal/invalid name '{bad}' to be rejected"
            );
        }

        let ok = resolve_vault_path(base, "produccion").unwrap();
        assert_eq!(ok, base.join("produccion.lexi"));
        let ok2 = resolve_vault_path(base, "mi_boveda.lexi").unwrap();
        assert_eq!(ok2, base.join("mi_boveda.lexi"));
    }

    #[cfg(unix)]
    #[test]
    fn test_saved_vault_has_0600_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let vault_path = unique_temp_vault("perms");
        save_mappings_auto(&vault_path, &[], Some("secret123")).unwrap();
        let mode = fs::metadata(&vault_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "Vault file should be 0600 on Unix");
        let _ = fs::remove_file(&vault_path);
    }
}
