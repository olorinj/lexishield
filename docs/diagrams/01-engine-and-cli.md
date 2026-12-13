# Diagramas Mermaid: CLI y Motor Core (`src/main.rs`, `src/engine/`)

## 1. Enrutamiento CLI (`src/main.rs`)

```mermaid
flowchart TD
    A["Inicio CLI (lexishield)"] --> B["Parseo de argumentos (clap)"]
    B --> C{"Subcomando"}
    C -- "protect / obfuscate" --> D["Cargar config + bóveda (.lexi)"]
    D --> E["Engine::obfuscate_text / obfuscate_office_file"]
    E --> F{"¿--save-plain-as?"}
    F -- "Sí" --> G["Guardar copia decodificada en claro"]
    F -- "No" --> H["Escribir salida protegida + actualizar bóveda"]
    C -- "restore / deobfuscate" --> I["Engine::deobfuscate_text / deobfuscate_office_file"]
    C -- "scan" --> J["Escaneo recursivo de directorio con DetectorRegistry"]
    C -- "vault" --> K["Gestión de bóvedas (crear, listar, fusionar, exportar)"]
    C -- "backup" --> L["Backup cifrado Bzip2 + AES-256"]
    C -- "watch" --> M["Monitorización continua de portapapeles/rutas"]
    C -- "config" --> N["Mostrar, validar o resetear ~/.lexishield/config.toml"]
```

---

## 2. Motor Principal (`src/engine/mod.rs`)

### `obfuscate_text` / `deobfuscate_text` / `transform_text`
```mermaid
flowchart TD
    A["transform_text(text, format, reverse)"] --> B["Obtener replacement_map y substring_keys de MappingManager"]
    B --> C{"¿encoded_payload_mode?"}
    C -- "ExpandClear" --> D["inspect_and_expand_encoded(text)"]
    D --> E{"¿merge_encoded_chunks?"}
    E -- "Sí" --> F["Usar merged_chunks_text"]
    E -- "No" --> G["Usar expanded_text"]
    C -- "Off / Reencode" --> H["Usar text original"]
    F --> I["FormatOrchestrator::process_content_with_substring_keys"]
    G --> I
    H --> I
    I --> J["Validator::validate_roundtrip / validate_idoc"]
    J --> K["Devolver (result_text, ObfuscationReport)"]
```

### `obfuscate_office_file` / `deobfuscate_office_file`
```mermaid
flowchart TD
    A["Entrada archivo Office (.docx / .xlsx / .pptx)"] --> B["Inspección ZIP anti-Zip-Bomb (tamaño y ratio)"]
    B --> C["Obtener replacement_map y substring_keys"]
    C --> D["OfficeAdapter::process_office_with_substring_keys"]
    D --> E["Procesar XML internos vía XmlAdapter"]
    E --> F["Reempaquetar archivo Office protegido/restaurado"]
```

---

## 3. Gestor de Mapeos (`src/engine/mapping_manager.rs`)

```mermaid
flowchart TD
    A["MappingManager"] --> B["get_replacement_map(reverse)"]
    B -- "reverse = false" --> C["Mapeo Original -> Seudónimo (excluye omitidos y '=')"]
    B -- "reverse = true" --> D["Mapeo Seudónimo -> Original"]
    A --> E["get_substring_keys(reverse)"]
    E --> F["Conjunto de claves marcadas para sustitución sin límite de palabra"]
    A --> G["register_or_update_mapping()"]
    G --> H["Verificar unicidad de seudónimo y evitar colisiones"]
```

---

## 4. Reemplazo Lineal (`src/engine/replacer.rs`)

```mermaid
flowchart TD
    A["CompiledReplacer::new_with_substring_keys"] --> B["Construir autómata Aho-Corasick (LeftmostLongest)"]
    B --> C["Guardar tabla skip_word_boundary por patrón"]
    C --> D["CompiledReplacer::replace(text)"]
    D --> E["Iterar coincidencias del autómata"]
    E --> F{"¿strict_word_boundaries && !skip_boundary?"}
    F -- "Sí" --> G{"¿is_word_boundary(text_bytes, start, end)?"}
    G -- "No" --> H["Omitir coincidencia parcial"]
    G -- "Sí" --> I["Emitir reemplazo"]
    F -- "No" --> I
    I --> J["Devolver (String resultante, replacements_count)"]
```

