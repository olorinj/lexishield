# Diagramas Mermaid: Adaptadores de Formato (`src/format_adapters/`)

## 1. Orquestador de Formatos (`src/format_adapters/mod.rs`)

```mermaid
flowchart TD
    A["process_content_with_substring_keys(text, format, map, strict_wb, sub_keys)"] --> B{"¿FormatType?"}
    B -- "Auto" --> C["Autodetectar JSON / XML / IDoc / Log / Text"]
    B -- "Idoc" --> D["IdocAdapter::process_idoc_with_substring_keys"]
    B -- "Json" --> E["JsonAdapter::process_json_with_substring_keys"]
    B -- "Xml" --> F["XmlAdapter::process_xml_with_substring_keys"]
    B -- "Log" --> G["LogAdapter::process_log_with_substring_keys"]
    B -- "Text" --> H["TextAdapter::process_text_with_substring_keys"]
```

---

## 2. Adaptadores Específicos

### `text_adapter.rs` y `log_adapter.rs`
```mermaid
flowchart TD
    A["TextAdapter / LogAdapter"] --> B["CompiledReplacer::new_with_substring_keys"]
    B --> C["Sustitución lineal en una pasada respetando strict_word_boundaries"]
    C --> D["Preservar marcas de tiempo y estructura de líneas de log"]
```

### `json_adapter.rs`
```mermaid
flowchart TD
    A["JsonAdapter::process_json_with_substring_keys"] --> B["Parsear árbol JSON (serde_json)"]
    B --> C["Recorrer valores String (sin alterar claves estructurales)"]
    C --> D["Aplicar anonymize_internet_message_id si aplica"]
    D --> E["Aplicar apply_single_pass_replacements_with_substring_keys"]
    E --> F["Serializar JSON preservando estructura"]
```

### `xml_adapter.rs` y `office_adapter.rs`
```mermaid
flowchart TD
    A["OfficeAdapter (.docx / .xlsx / .pptx)"] --> B["Descomprimir entradas XML relevantes"]
    B --> C["XmlAdapter::process_xml_with_substring_keys"]
    C --> D["Proteger nodos de texto y atributos seleccionados"]
    D --> E["Preservar etiquetas XML y espacios"]
    E --> F["Reempaquetar archivo Office"]
```

### `idoc_adapter.rs` (SAP IDoc)
```mermaid
flowchart TD
    A["IdocAdapter::process_idoc_with_substring_keys"] --> B["Dividir por delimitadores ASCII (^A 0x01, ^B 0x02, ^C 0x03)"]
    B --> C["Aplicar reemplazo sobre cada campo sin mutar delimitadores"]
    C --> D["Reconstruir trama SAP IDoc íntegra"]
```

