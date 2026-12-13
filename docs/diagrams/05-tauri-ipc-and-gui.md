# Diagramas Mermaid: Canal IPC Tauri y GUI (`src-tauri/src/main.rs`, `ui/src/App.svelte`)

## 1. Comandos Tauri IPC (`src-tauri/src/main.rs`)

```mermaid
flowchart TD
    A["Frontend Svelte (invokeTauri)"] --> B{"Comando Tauri"}
    B -- "obfuscate_content / deobfuscate_content" --> C["Engine::obfuscate_text / deobfuscate_text"]
    B -- "update_mapping_pair" --> D["Validar unicidad de seudónimo y actualizar bóveda"]
    B -- "scan_directory" --> E["Escaneo asíncrono + emitir eventos scan-progress"]
    B -- "list_all_vaults / change_vault_password_file / create_backup" --> F["VaultManager / Backup"]
    B -- "set_window_title" --> G2["Sincronizar título de ventana con idioma activo"]
    B -- "save_plain_decoded_*" --> G["Exportar texto/archivo decodificado sin ofuscar"]
    H["System Tray & Window Events"] --> I["CloseRequested / Resized -> close_action / minimize_to_tray"]
```

---

## 2. Flujo de la Interfaz GUI (`ui/src/App.svelte`)

### Vistas Principales y Navegación
```mermaid
flowchart TD
    A["App.svelte"] --> B["Transformación (Studio): Texto claro <-> Texto protegido"]
    A --> C["Scanner: Análisis de directorios y archivos"]
    A --> D["Pares (Pairs): Tabla paginada, filtros, ordenación y edición"]
    A --> E["Bóvedas (Vaults): Crear, abrir, fusionar y backups"]
    A --> F["Watch: Monitorización de portapapeles"]
    A --> G["Configuración & Logs"]
```

### Transformación y Coincidencias Parciales (`handleObfuscate` + `findPartialWordCandidates`)
```mermaid
flowchart TD
    A["handleObfuscate()"] --> B["invokeTauri('obfuscate_content')"]
    B --> C["Actualizar outputText y vaultMappings"]
    C --> D["findPartialWordCandidates(clearText, protectedText, mappings)"]
    D --> E{"¿Palabras completas con coincidencia parcial?"}
    E -- "Sí" --> F["Mostrar modal showPartialMatchModal"]
    F --> G["confirmPartialMatchProtection() -> update_mapping_pair -> handleObfuscate()"]
    E -- "No" --> H["Fin"]
```

### Rendimiento en Pares y Resaltado en RAM (`visiblePairs` + `highlightCacheRam`)
```mermaid
flowchart TD
    A["vaultMappings (>1000 pares)"] --> B["filteredPairs (searchLower precalculado + localeCompare)"]
    B --> C["visiblePairs = filteredPairs.slice(0, pairsRenderLimit)"]
    C --> D["IntersectionObserver (observePairsLoadMore) carga +100 filas al hacer scroll"]
    A --> E["renderHighlightedTokens()"]
    E --> F["highlightCacheRam (Map + RegExp en RAM sin escritura en disco)"]
```

