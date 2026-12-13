# Diagramas Mermaid: Bóveda, Seguridad e Infraestructura

## 1. Bóveda y Criptografía (`src/vault.rs`, `src/crypto.rs`)

```mermaid
flowchart TD
    A["VaultManager (load / save / merge)"] --> B["Derivar clave maestra con Argon2id (salt único)"]
    B --> C["Cifrar / Descifrar payload JSON con ChaCha20-Poly1305"]
    C --> D["Persistencia atómica en .lexi (permisos 0600)"]
    D --> E["Zeroize de clave y buffers en memoria tras uso"]
    F["change_vault_password(name, current, new)"] --> G{"¿Bóveda ya cifrada?"}
    G -- "Sí" --> H["Validar current_password y descifrar mapeos"]
    G -- "No" --> I["Cargar mapeos en texto plano"]
    H --> J["Re-cifrar y guardar atómicamente con new_password"]
    I --> J
```

---

## 2. Backups Cifrados (`src/backup.rs`)

```mermaid
flowchart TD
    A["create_backup / restore_backup"] --> B["Comprimir bóveda con Bzip2"]
    B --> C["Cifrar flujo con AES-256-GCM / clave derivada"]
    C --> D["Guardar archivo .lexibak con verificación de integridad"]
```

---

## 3. Cargas Codificadas (`src/encoded_content.rs`)

```mermaid
flowchart TD
    A["inspect_and_expand_encoded(text)"] --> B["Detectar bloques Base64, Hexadecimal y URL-encoded"]
    B --> C["Decodificar a texto claro legible (expanded_text)"]
    C --> D{"¿Fragmentos multiparte?"}
    D -- "Sí" --> E["Unir fragmentos en merged_chunks_text"]
    D -- "No" --> F["Mantener expanded_text"]
```

---

## 4. Validación, Caché, Aprendizaje, Portapapeles, Config y Logger

```mermaid
flowchart TD
    A["validator.rs"] --> A1["validate_roundtrip / validate_idoc: verificar integridad estructural"]
    B["cache.rs"] --> B1["Hash de configuración y mapeos en memoria para acelerar repeticiones"]
    C["learning.rs"] --> C1["record_detector_feedback: ajustar preferencias locales de tipo"]
    D["clipboard.rs"] --> D1["Lectura/escritura y borrado temporizado del portapapeles"]
    E["config.rs"] --> E1["Cargar/migrar ~/.lexishield/config.toml (--reset-config)"]
    F["logger.rs"] --> F1["Trazas estructuradas a stderr sin PII"]
```

