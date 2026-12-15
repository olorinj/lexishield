# Changelog

Todos los cambios notables de este proyecto se documentarán en este archivo.

El formato se basa en [Keep a Changelog](https://keepachangelog.com/es-ES/1.0.0/),
y este proyecto se adhiere a [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [3.1.0] - 2026-12-14

### Añadido (Detección contextual y rutas híbridas)
- **Detector contextual clave-valor en logs, XML y YAML (`src/detectors/contextual_kv.rs`, `[contextual_keys]` en `config.toml`):** Detecta automáticamente valores asociados a claves conocidas (Identidad/Usuario como `user="DATOS"`, Credenciales/Secretos, Infraestructura/Host y Cliente/Org) en logs KVP/Logfmt/CEF/Syslog, atributos/etiquetas XML, pares YAML, cadenas de conexión (`Data Source=`, `User Id=`, `Initial Catalog=`, URIs `postgres://user:pass@host/db`), parámetros de consulta URL (`?token=...&user=...`), cabeceras HTTP (`Authorization`, `X-API-Key`, cookies de sesión) y flags CLI (`--password=`, `--token`, `--user=`), excluyendo plantillas (`${VAR}`, `{{var}}`, `%VAR%`) y cuentas de sistema (`root`, `system`, `localhost`), con propagación global biyectiva.
- **Detectores estructurales de JWT y claves privadas PEM (`src/detectors/secrets_and_paths.rs`):** Detección y anonimización biyectiva de tokens JWT (preservando forma de 3 segmentos `eyJ_ANON_...`) y bloques `-----BEGIN ... PRIVATE KEY-----` (conservando cabeceras y sustituyendo el cuerpo por `PEM_KEY_REDACTED_...`).
- **Coherencia *case-insensitive* en protección y restauración (`src/engine/mapping_manager.rs`, `src/engine/replacer.rs`, `src/engine/mod.rs`):** Unificación de variantes de mayúsculas/minúsculas (`SRV-AD-01` / `srv-ad-01`, `DATOS` / `datos`) para identificadores técnicos y de identidad en protección, y restauración tolerante a cambios de *case* introducidos por el LLM (`USER_7B9B` ↔ `user_7b9b`) en tiempo lineal $O(N)$.
- **Ofuscación híbrida inteligente de rutas de disco y URLs (`src/detectors/mod.rs`, `src/engine/mod.rs`):** Cuando una ruta de disco o URL contiene partes ya mapeadas en la bóveda (originales o pseudónimos) o entidades internas (IP/correo), el motor preserva la estructura legible de la ruta sustituyendo solo las partes sensibles y evitando doble ofuscación o descarte de partes restantes.

### Seguridad (OWASP Top 10:2025)
- **Prevención de Path Traversal en bóvedas (`A01:2025`, `src/vault.rs`):** Nueva validación `resolve_vault_path` que rechaza separadores de ruta (`/`, `\`), `..`, nombres ocultos, caracteres de control y rutas absolutas en todas las operaciones de bóveda, con tests de regresión.
- **CSP estricto y aislamiento WebView (`A02:2025`, `src-tauri/tauri.conf.json`):** Activada política Content Security Policy explícita y deshabilitada la exposición global `withGlobalTauri: false`.
- **Permisos restrictivos Unix `0700`/`0600` (`A02:2025`, `src/config.rs`, `src/crypto.rs`, `src/backup.rs`):** Aplicados permisos `0700` al directorio `~/.lexishield/` y `0600` a bóvedas `.lexi`, `.bak`, `.tmp`, `config.toml`, `rules.toml` y copias `.tar.bz2`, más límite anti-bomba de descompresión (512 MB) en `restore_backup_to_dir`.
- **Zeroización en memoria (`A04:2025`, `Cargo.toml`, `src/crypto.rs`):** Integrado el crate `zeroize` (`Zeroizing<T>`) para borrado seguro de claves derivadas Argon2id y buffers JSON descifrados al salir de ámbito.
- **Eliminación de fugas de PII (`A04:2025` / `A09:2025`, `src/clipboard.rs`, `src-tauri/src/main.rs`):** Eliminado el paso de texto sensible por argumentos CLI a `qdbus`/`qdbus6` (visible en `/proc`) y redactado el valor `original` en los registros `log::info!` de `update_mapping_pair`.

### Rendimiento (Motor Rust)
- **Compilación única de `CompiledReplacer` (`O(N × M)` → `O(N)`):** `XmlAdapter`, `JsonAdapter`, `IdocAdapter` y `OfficeAdapter` compilan ahora el autómata Aho-Corasick una sola vez por documento/archivo en lugar de recompilarlo por cada nodo u hoja.
- **Pipeline Office/ZIP optimizado (`src/format_adapters/office_adapter.rs`, `src-tauri/src/main.rs`):** Nueva inspección `inspect_zip_resources_from_path` sin cargar el fichero completo en RAM, copia directa `raw_copy_file` para entradas multimedia no-XML (imágenes/fuentes) y vía rápida `rpr1 == rpr2` en consolidación de runs Word.
- **Parseo JSON en una sola pasada (`src/format_adapters/json_adapter.rs`, `src/engine/mod.rs`):** Eliminado el doble parseo JSON y las asignaciones `to_lowercase()` por hoja mediante `eq_ignore_ascii_case`.
- **Escaneo de directorios $O(1)$ (`src-tauri/src/main.rs`):** Sustituido `get_mappings().len()` por `MappingManager::count()` y `clone()+clear()` por `std::mem::take`.

### Mejorado (UI/UX y Tauri/Svelte)
- **IPC asíncrono y guardado en lote (`src-tauri/src/main.rs`, `ui/src/App.svelte`):** Convertidos `obfuscate_content`, `deobfuscate_content` y `scan_content` a `async fn` + `spawn_blocking`, y añadido `batch_update_mapping_pairs` para eliminar el bucle N+1 de escrituras en disco al omitir/reactivar múltiples pares.
- **Modularización y ergonomía Svelte (`ui/src/lib/`):** Extraídos `editorMetrics.js` (`TextEncoder` y gutter cacheados), `ConfirmModal.svelte` y `GlobalToast.svelte`, eliminando el 100% de llamadas bloqueantes `alert()` y `confirm()`.
- **Fugas, accesibilidad y ventana (`ui/src/App.svelte`, `src-tauri/src/main.rs`):** Corregida fuga del listener `scan-progress` en `onDestroy`, throttle de 2 s en `mousemove`, soporte de teclado/ARIA (`tabindex`, `role="button"`, `aria-sort`) en overlays y cabeceras ordenables, clamping dinámico de altura de ventana al monitor actual y localización dinámica del menú del tray (`update_tray_labels`).

### Añadido (Interfaces gráficas paralelas)
- **GUI nativa en `egui / eframe` (`src-egui/`):** Crate paralelo 100% Rust puro sin WebView (MIT/Apache-2.0) compartiendo el motor `lexishield` y los catálogos `ui/src/locales/*.json`, con las 5 pestañas (*Transformación*, *Pares* virtualizado con `TableBuilder`, *Bóvedas*, *Monitor*, *Ajustes*), doble barra adaptativa, modo privacidad y ayuda contextual `❔`.
- **GUI nativa y móvil en `Slint` (`src-slint/`):** Crate paralelo declarativo Fluent/Material sin WebView con atribución *Royalty-Free*, compartiendo el motor `lexishield` y los catálogos i18n, con las 5 pestañas, ayuda contextual `❔` y feature opcional `mobile` preparada para compilación Android en `dev-forge`.

### Documentación
- Sincronizados `README.md`, `docs/architecture.md`, `docs/specs.md`, `docs/contributing.md` y `CHANGELOG.md` (enlaces relativos, corrección de erratas y eliminación de cabeceras duplicadas).

## [3.0.1] - 2026-12-13

### Añadido
- **Poner y cambiar contraseña de bóvedas (`src/vault.rs`, `src-tauri/src/main.rs`, `ui/src/App.svelte`):** Añadida `change_vault_password` / `change_vault_password_file` y el botón 🔑 en cada tarjeta de la pestaña *Bóvedas* para cifrar bóvedas sin contraseña o cambiar la contraseña de bóvedas ya cifradas (exigiendo siempre nueva contraseña no vacía y sincronizando la bóveda activa en memoria).
- **Detección interactiva de coincidencias parciales (`ui/src/App.svelte`):** Tras proteger un texto, si algún token activo aparece como subcadena dentro de una palabra completa no codificada por `strict_word_boundaries`, se muestra un diálogo de confirmación para incluir y proteger las palabras completas seleccionadas.
- **Documentación y diagramas Mermaid (`docs/architecture.md`, `docs/diagrams/*.md`, `README.md`):** Añadido el grafo general end-to-end y la colección completa de diagramas Mermaid por módulo y función (CLI, Motor, Detectores, Adaptadores, Bóveda/Seguridad, Tauri IPC y GUI).

### Mejorado
- **Internacionalización en modo oración y eliminación de textos hardcodeados (`ui/src/locales/*.json`, `src-tauri/tauri.conf.json`, `src-tauri/src/main.rs`, `ui/src/App.svelte`):** Título de ventana sincronizado dinámicamente según el idioma activo (`set_window_title` + `app.window_title`) en modo oración, filtros de diálogos de archivo localizados (`dialogs.*`), normalización a modo oración en todos los idiomas y completado de las 5 claves faltantes en `detectors.*`.
- **Rendimiento en bóvedas con >1000 pares (`ui/src/App.svelte`):** Carga incremental por bloques de 100 filas en la tabla *Pares* (`IntersectionObserver`), comprobación de selección $O(1)$ con `Set` y caché de expresiones regulares de resaltado **estrictamente en memoria RAM** (sin escritura en disco).
- **Vista Pares (GUI):** Añadido filtro de visibilidad (**Todos / Protegidos / Ignorados**) y ordenación clicable por cabeceras (**Tipo**, **Original**, **Protegido**).

### Corregido
- **Detector de rutas Windows (`src/detectors/secrets_and_paths.rs`):** Restringida `WINDOWS_PATH_REGEX` para excluir comillas tipográficas (`‘`, `’`, `“`, `”`, `«`, `»`), espacios en el segmento final y puntos finales de frase, evitando capturar texto narrativo tras rutas como `C:\Windows’ ...` o `c:\inetpub\wwwroot\extranet\web.config”. ...`.
- **Unicidad de sustituciones en modo manual:** Bloqueada la asignación de una misma sustitución a dos valores originales distintos tanto en la GUI como en el backend (`update_mapping_pair`).
- **Cabecera de tabla en Pares:** Corregido el solapamiento del `<thead>` sticky con la primera fila al redimensionar o hacer scroll (`z-10` y fondo opaco).
- **Codificación i18n en GUI:** Corregida la doble codificación UTF-8 en `ui/src/locales/{de,en,es,fr,it,zh}.json`.

## [3.0.0] - 2026-11-25
*Lanzamiento Mayor: Arquitectura Integral de Internacionalización (i18n) estándar GNU Gettext (PO-First) para los 6 idiomas clave más hablados de Europa y el Mundo, motor de detección y expansión bidireccional de cargas codificadas (Base64, Hex, URL-encoding), adaptador de formato SAP IDoc con delimitadores de control ASCII, exportación en texto plano decodificado y nuevos detectores de alta sensibilidad para secretos y rutas.*

### Añadido
- **📑 Adaptador y Autodetección de Formato SAP IDoc (`src/format_adapters/idoc_adapter.rs`)**:
  - Detección y procesamiento nativo de tramas SAP IDoc estructuradas mediante caracteres de control ASCII: `^A` (`0x01`, separador de campo), `^B` (`0x02`, separador de segmento) y `^C` (`0x03`, separador de registro).
  - Preservación determinista de delimitadores de control durante transformaciones bidireccionales (`protect` / `restore`).
  - Validación de esquema en `validator.rs` (`validate_idoc`) para verificar que el recuento de delimitadores no sufre mutaciones.
  - Soporte explícito en CLI (`-f idoc`), backend Tauri y selectores de formato de la GUI.
- **📄 Exportación y Guardado en Texto Plano Decodificado con Otro Nombre (`--save-plain-as`)**:
  - Nueva capacidad para expandir contenidos codificados legibles (Base64, Hexadecimal, URL) y tramas SAP IDoc a texto plano legible sin ofuscar, guardándolos bajo una ruta o nombre independiente sin modificar el archivo original.
  - Integración en CLI (`--save-plain-as <PATH>`) en comandos de protección.
  - Nuevos comandos Tauri `save_plain_decoded_file` y `save_plain_decoded_text`.
  - Integración en el modal unificado de soltar archivos en la GUI con casilla dedicada, configuración de sufijo (`.plain`), vista previa dinámica del nombre de archivo y botón directo de guardado en plano desde la cabecera de Studio.
- **🌐 Arquitectura Multiidioma Completa (i18n) PO-First / GNU Gettext**:
  - Soporte nativo para 6 idiomas globales: **Inglés (`en`)**, **Español (`es`)**, **Francés (`fr`)**, **Alemán (`de`)**, **Italiano (`it`)** y **Chino Mandarín simplificado (`zh`)**.
  - Plantilla estándar de traducción `po/lexishield.pot` y catálogos en `po/*.po` compatibles con herramientas de la comunidad como **Poedit**, **Weblate** y **Crowdin**.
  - Script automatizado `scripts/sync_i18n.py` que compila bidireccionalmente los ficheros `.po` hacia diccionarios JSON reactivos en la GUI (`ui/src/locales/*.json`) y catálogos en Rust (`src/i18n/*.rs`) con 0 ms de latencia en tiempo de ejecución.
  - Redacción estricta en modo oración / modo frase en español para textos de interfaz, botones, diálogos y tooltips.
  - Resolución inteligente de idioma según prioridad: CLI (`--lang`), configuración TOML (`~/.lexishield/config.toml`), variables de entorno del sistema (`LANG`, `LC_ALL`, `LC_MESSAGES`) y fallback a inglés.
  - Localización en la GUI de pestañas de navegación, paneles de texto claro y protegido, marcadores de posición, botones de acción, diálogos y selectores.
- **🔐 Detección y Expansión Bidireccional de Cargas Codificadas (`src/encoded_content.rs`)**:
  - Detección y decodificación automática de payloads Base64 (UTF-8 y UTF-16LE), cadenas Hexadecimales y URL-encoding en logs y ficheros estructurados (CSV, XML, JSON).
  - Tres modos de operación: `reencode` (por defecto, desofusca, protege y vuelve a codificar biyectivamente), `clear` (expande a texto claro para inspección por la IA) y `off` (ignora).
  - Integración en la GUI de botones interactivos para alternar entre texto en claro y re-codificación, con soporte para fusión de fragmentos (`merge_chunks`).
- **🛡️ Nuevos Detectores de Secretos y Rutas de Archivos**:
  - Detector de secretos y claves criptográficas (`SecretKey`): API keys, machineKey de IIS/ASP.NET, tokens de sesión y hashes de autenticación.
  - Detector de rutas de sistema de archivos (`FilePath`): Rutas absolutas Windows (`C:\inetpub\...`, UNC `\\servidor\...`) y Unix (`/var/log/...`, `/etc/...`).

### Corregido
- **🪟 Normalización de Rutas de Bóveda y Arranque en Windows**:
  - Extracción robusta del nombre base de bóvedas (`vaultPath.split(/[/\\]/).pop()`) para evitar errores en Windows donde las rutas con separador `\` no identificaban correctamente la bóveda activa.
  - Carga síncrona inicial de traducciones en `ui/src/i18n.js` para erradicar parpadeos de claves sin traducir durante el arranque de la GUI.
  - Corrección de duplicación de clave `version` en `Cargo.toml` que bloqueaba la resolución de `cargo metadata` en entornos de compilación Windows.

### Modificado
- Actualizada la interfaz de línea de comandos en `src/main.rs` con soporte global de `--lang`, `--format idoc` y `--save-plain-as`.
- Actualizados los manifiestos del proyecto a la versión mayor `3.0.0` (`Cargo.toml`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `ui/package.json`).

## [2.2.0] - 2026-11-03
*Rediseño ergonómico de la pestaña Opciones (Smartbar Tier 2 fija, control de minimización a la bandeja, desplegables limpios y 4 bloques funcionales), estandarización terminológica universal a Proteger / Restaurar con soporte recursivo de directorios y blindaje activo de seguridad.*

### Añadido
- **⚙️ Smartbar Tier 2 fija en la pestaña Opciones**:
  - Incorporación de barra de herramientas superior persistente con los botones *Guardar Configuración*, *Restablecer*, *Ver Logs* y el conmutador de *Depuración*, eliminando la necesidad de desplazarse hasta el final de la página.
- **📥 Minimización configurable a la bandeja del sistema (`minimize_to_tray`)**:
  - Nueva preferencia independiente en `config.toml` y en la GUI que permite decidir si al pulsar el botón de minimizar `[-]` la ventana se mantiene en la barra de tareas habitual o se envía directamente a la bandeja del sistema junto al reloj, diferenciándolo claramente del ciclo de vida del botón cerrar `[X]`.
- **📂 Procesamiento recursivo de directorios en `protect` y `restore`**:
  - Los comandos `protect` y `restore` de la CLI ahora aceptan directorios completos en `-i`, recorriéndolos de manera recursiva (`-r`, respetando `.gitignore` y `.lexiignore`) y generando los archivos protegidos o restaurados en el árbol de destino (`-o`) o con sufijos seguros (`.protegido` / `.restaurado`).
- **🤖 Modo desatendido (`-y` / `LEXISHIELD_FORCE=1`) para advertencias de recursos**:
  - Permite confirmar automáticamente las advertencias de descompresión de contenedores ZIP/Office en pipelines CI/CD y procesamientos masivos por lotes.

### Modificado
- **🎯 Estandarización terminológica universal a Proteger / Restaurar**:
  - Promoción de `protect` y `restore` como subcomandos primarios de la CLI y valores por defecto en `watch --direction` (conservando `obfuscate` y `deobfuscate` como alias 100% compatibles), alineando la CLI, la GUI y toda la documentación del proyecto.
- **🧩 Reorganización conceptual de Opciones en 4 bloques funcionales**:
  - Agrupación lógica y equilibrada en: *1. Motor de Protección* (con selector de *Nivel de protección*: Completo, Técnico & Red, Datos Personales & RGPD), *2. Ventana y Sistema*, *3. Portapapeles y Avisos* y *4. Apariencia y Seguridad*.
- **🧹 Limpieza visual de menús desplegables (`<select>`)**:
  - Eliminación total de emojis e iconos dentro de las opciones de los menús desplegables de configuración para lograr una lectura limpia, nítida y homogénea en todos los sistemas operativos.

### Seguridad
- **🛡️ Inspección preventiva de recursos y protección ante Zip Bombs (Linux y Windows)**:
  - Incorporación de `OfficeAdapter::inspect_zip_resources` y detección de RAM libre nativa (`/proc/meminfo` en Linux y `GlobalMemoryStatusEx` en Windows) para calcular de antemano el tamaño descomprimido proyectado y contrastarlo con la memoria disponible del equipo, emitiendo una advertencia interactiva de confirmación al usuario tanto en la CLI como en la GUI si el archivo conlleva riesgo de agotamiento de memoria.
- **🔒 Sanitización e inmunización de argumentos en subprocesos externos (Pandoc)**:
  - Validación estricta de rutas (`SyntaxValidator::validate_external_cli_path`) para bloquear nombres que comiencen por `-` o contengan caracteres de control, aislando los argumentos posicionales mediante el separador `--`.
- **⚡ Límites de memoria en compilación de reglas regex personalizadas**:
  - Uso de `RegexBuilder` con `size_limit` y `dfa_size_limit` acotados a 2 MB en `custom.rs` para evitar agotamiento de memoria por patrones maliciosos.
- **🧪 Suite dedicada de pruebas adversarias (`tests/security_tests.rs`)**:
  - Cobertura automatizada contra inyección de flags CLI, resistencia anti-manipulación de bits en bóvedas ChaCha20-Poly1305, inspección de contenedores ZIP y prevención de *Zip-Slip* en restauración de copias de seguridad.

## [2.1.0] - 2026-10-29
*Actualización integral de experiencia de usuario: Renombrado conceptual a Transformación, refactorización de barras secundarias Tier 2 (Smartbars), resiliencia multiplataforma de portapapeles en Linux (Wayland/X11/KDE), búsqueda reactiva con botón de vaciado rápido y alineación integral de documentación.*

### Añadido
- **🔍 Botón de vaciado rápido en filtro de búsqueda de Pares**:
  - Incorporación de botón reactivo `✕` en el campo de búsqueda de tokens para limpiar filtros instantáneamente.
- **⚡ Modo Markdown con ofuscación reactiva automática**:
  - Al conmutar al modo Markdown en Transformación teniendo texto claro cargado, la aplicación genera reactivamente la ofuscación Markdown sin requerir clics adicionales.
- **📋 Acceso directo de monitorización Tier 2 en Portapapeles**:
  - Integración del conmutador de inicio/detención de escucha (`Monitorizar` / `Detener`) directamente en la barra secundaria Smartbar Tier 2 de Portapapeles.
- **✨ Fusión Arquitectónica de Escáner y Studio**:
  - Unificación completa de la experiencia de usuario en la pestaña principal **Transformación**:
    - *Transformación Bidireccional*: Paneles simétricos de *Texto claro* y *Texto protegido* con puente direccional interactivo, soporte Drag & Drop dividido y telemetría de caracteres/líneas.
    - *Desglose y Auditoría*: Tabla categorizada de hallazgos (Red, Identidad, Sistemas, Contacto/Claves), barra de distribución cromática, filtrado por tipo y botón de adición directa de correspondencias a la bóveda.
- **📋 Cadena de Respaldo Híbrida de Portapapeles en Linux (Wayland / X11 / KDE)**:
  - Implementación en Rust (`src/clipboard.rs`) de mecanismos automáticos de fallback cuando `arboard` falla por inaccesibilidad del servidor X11:
    - *Wayland*: Ejecución de `wl-paste` y `wl-copy` mediante pipes estándar.
    - *KDE Plasma*: Interacción nativa con el demonio Klipper mediante llamadas D-Bus con `qdbus6` / `qdbus`.
    - *X11*: Respaldo clásico mediante utilidades `xclip` y `xsel`.
  - El bucle CLI (`watch_clipboard_loop`) inicializa el portapapeles de manera resiliente sin abortar la ejecución ante fallos de backend nativo.
  - Banner informativo y diagnóstico activo en la interfaz gráfica ante problemas de permisos o paquetes faltantes en Linux.
- **⏱️ Historial Temporal de Sesión en Memoria RAM**:
  - Almacenamiento local volátil (Zero-Knowledge) de las últimas 30 transformaciones en Transformación, permitiendo restaurar estados anteriores con un solo clic.
- **⌨️ Atajos de Teclado Centralizados en el Sistema de Ayuda**:
  - Pestaña dedicada *⌨️ Atajos de Teclado* en el modal de Ayuda contextual, invocable en cualquier momento mediante la tecla `?` o el botón de ayuda.
- **🛡️ Gestión Persistente de Perfiles de Sensibilidad en Opciones**:
  - Selector de perfiles (*Completo*, *DevOps & Red*, *RGPD & Identidad*) ubicado en la pestaña **Opciones**, con persistencia local automática (`localStorage`) entre sesiones.

### Modificado
- **🎯 Renombrado de Pestaña Principal a Transformación y Armonización Conceptual**:
  - Sustitución unificada del término *Studio* por **Transformación** en navegación Tier 1, textos explicativos, descripciones de configuración y documentación técnica.
  - Simplificación de la barra Tier 2 de Transformación: reubicación de la acción **Limpiar todo** a la barra superior secundaria y eliminación de redundancias.
  - Retirada de botones duplicados de restauración y auto-copiado en la zona inferior de paneles para una interfaz más despejada.
  - Actualización de marcadores de posición y ayudas para evitar sugerir escritura manual errática cuando los paneles actúan como receptores directos de pegado o archivos.
- **💾 Estandarización de Etiquetas de Respaldo en Bóvedas**:
  - Botones unificados a **Backup LexiShield** y **Restaurar LexiShield** tanto en barras secundarias como en modales de confirmación para eliminar ambigüedades con archivos `.bak` sueltos.
- **📐 Estandarización de Escala y Contenedores de Iconos (5 Niveles Unificados)**:
  - Normalización geométrica de todos los iconos de la interfaz en [ui/src/App.svelte](ui/src/App.svelte) para eliminar discrepancias de tamaño entre sistemas operativos:
    - *Nivel 1 (Botones de acción cuadrados)*: Normalizados a `w-8 h-8 rounded-xl text-sm flex items-center justify-center` (cabecera general, Transformación, puente direccional, cierres de modales).
    - *Nivel 2 (Banners informativos y consejos)*: Tipos e iconos alineados uniformemente a `text-base shrink-0`.
    - *Nivel 3 (Cápsulas de cabecera de modales)*: Tarjetas distintivas unificadas a `w-10 h-10 rounded-xl text-xl flex items-center justify-center`.
    - *Nivel 4 (Estados vacíos)*: Estandarizados a `text-3xl mb-2`.
    - *Nivel 5 (Botones de descartar consejos)*: Homogeneizados a `text-xs px-2 py-0.5 rounded`.
- **🎨 Ergonomía y Limpieza Visual de la Barra Superior de Transformación**:
  - Botón de auto-copiado al portapapeles rediseñado a formato de conmutador cuadrado (`w-8 h-8`) con cambio dinámico de icono (`📋` activo / `📄` inactivo).
  - Reubicación de la acción **"Auditar Texto"** dentro de la cabecera del panel **"Texto claro"**, donde reside el contexto operativo de los datos en claro.
  - Retirada de desplegables y botones redundantes de la cabecera superior para evitar desbordamientos horizontales.

### Corregido
- **🛡️ Preservación de Edición en Paneles de Transformación**:
  - Corrección de la reactividad que desmontaba el elemento `<textarea>` al pulsar la primera tecla si las etiquetas de tokens estaban activadas, garantizando ahora escritura y pegado estables sin pérdida de foco.
- **🙈 Cobertura Universal del Modo Privacidad (*Privacy Blur*)**:
  - Aplicado desenfoque condicional a los valores originales confidenciales en la tabla de la pestaña **Pares de Tokens**.
  - Desenfoque aplicado al campo de texto original en el modal **Añadir Par**.
  - Desenfoque aplicado al texto capturado y a las fichas de tokens en el historial del **Portapapeles**.
- **🔍 Observabilidad en el Sondeo de Portapapeles**:
  - Eliminado el silenciamiento de errores en `startWatchPolling()`; las incidencias de acceso al portapapeles ahora se notifican de inmediato en la barra de estado y en la vista de portapapeles.

## [2.0.1] - 2026-10-21
*Actualización de compatibilidad CI/CD y motor contextual estructurado para eventos de seguridad y SIEM (Wazuh / Windows EventLog / Sysmon), modernización estética y ergonomía.*

### Añadido
- **🛡️ Adaptador JSON Jerárquico y Perfil SIEM / Wazuh / Windows Events (`json_adapter.rs`)**:
  - Detección e inspección semántica mediante rutas jerárquicas (JSON Path) para eventos de seguridad.
  - Clasificación forzada y generación de pseudónimos para equipos y servidores (`agent.name`, `manager.name`, `workstationName`, `system.computer`).
  - Mapeo automático de identidades Windows: usuarios (`targetUserName`, `subjectUserName`), dominios NetBIOS (`targetDomainName`, `domain`) y SIDs de cuentas (`targetUserSid`, `subjectUserSid`).
  - Anonimización adaptativa de cabeceras de correo `InternetMessageId` (RFC 5322), preservando el sufijo del dominio base corporativo (`*.service-*.example.com`).
  - Lista de protección universal de SIDs estándar de Windows (`S-1-0-0`, `S-1-1-0`, `S-1-5-18`, etc.) que jamás son ofuscados.
- **🔒 Prevención Inteligente de Falsos Positivos y Falsos Negativos**:
  - Protección de claves y máscaras técnicas hexadecimales (`keywords`, `targetLogonId`, `subjectLogonId`, `eventId`, etc.) condicionada al contexto del árbol JSON o formato de flag (`0x...`).
  - Garantiza que campos `keywords` en JSONs arbitrarios de negocio o marketing continúen siendo escaneados y ofuscados sin omisiones indebidas.
- **🔄 Versionado Dinámico Basado en Ramas Git**:
  - Sincronización automática de versiones en compilaciones locales ([`compilar.sh`](compilar.sh) y [`compilar.ps1`](compilar.ps1)) asociadas al nombre de la rama activa (ej. `v2.0.1`).
- **🔄 Flujo Bidireccional y Paneles Interactivos en Studio (`Desofuscado` y `Ofuscado`)**:
  - Paneles renombrados a **Desofuscado** (texto en claro / original) y **Ofuscado** (texto protegido / seudónimos), ambos con capacidad de edición directa y telemetría en tiempo real.
  - Restricción y activación inteligente de acciones: pegar o escribir en *Desofuscado* habilita exclusivamente el modo **Ofuscar** (`Desofuscado ➔ Ofuscado`); pegar o escribir en *Ofuscado* habilita exclusivamente el modo **Desofuscar** (`Ofuscado ➔ Desofuscado`).
  - Puente central interactivo entre paneles con botón direccional dinámico (`[ 🛡️ Ofuscar ➔ ]` / `[ ⮜ Desofuscar 🔄 ]`) y conmutador manual de dirección `[ ⇄ ]`.
  - Arrastrar y soltar (*Drag & Drop*) contextual dividido: soltar un archivo sobre el panel *Desofuscado* ejecuta la ofuscación (`reverse: false`); soltar sobre el panel *Ofuscado* ejecuta la desofuscación (`reverse: true`) restaurando los datos con la bóveda.
  - Botones de archivo directos en la cabecera de cada panel (*"Ofuscar Fichero..."* y *"Desofuscar Fichero..."*).
- **🗔 Ergonomía de Escritorio y Bandeja del Sistema (System Tray)**:
  - Soporte nativo para minimizar y residir en la bandeja del sistema (junto al reloj de Windows), permitiendo ocultar y restaurar la ventana al hacer clic en el icono o cerrar/minimizar la aplicación.
  - Soporte integral de Arrastrar y Soltar (*Drag & Drop*) para analizar archivos o directorios completos arrastrándolos directamente sobre la vista del Escáner o sobre Studio.
  - Nuevo panel interactivo en el Escáner para pegar y auditar texto al vuelo con botón de puente rápido hacia Studio (*"Enviar a Studio"*).
  - Activada por defecto la opción *"Guardar en copia sufijada"* (`copyMode = true`) en Studio para evitar sobreescritura accidental de archivos de origen.
  - El botón *"Limpiar"* de Studio restablece ahora de forma atómica tanto la entrada original como el resultado procesado.
  - Botón *"Limpiar"* en el panel de texto del Escáner y botón *"Limpiar Resultados"* en la barra de acciones para reiniciar la vista sin perder el contexto.
  - Configuración personalizada del método de ingesta de archivos y carpetas en Opciones (`file_selection_mode`: `"ambos"`, `"arrastrar"`, `"botones"`), exigiendo que al menos uno de los métodos permanezca siempre habilitado.
  - **Modo Privacidad en Pantalla (*Privacy Blur*)**: botón rápido de ocultación en cabecera para compartir pantalla en videollamadas desenfocando los valores confidenciales originales, con revelado temporal al pasar el cursor.
  - **Personalización Completa de Ergonomía**: selector de tamaño de fuente (`small`, `medium`, `large`), tema visual persistente (`system`, `dark`, `light`), control de minimizado a bandeja al pulsar `[X]` (`close_to_tray`) y sufijo personalizable para copias procesadas (`output_suffix`).
  - **Auto-Bloqueo de Bóveda por Inactividad**: temporizador configurable (1, 5, 15 o 30 minutos) que descarga de forma segura de la memoria RAM la contraseña y los mapeos ante la inactividad del usuario.
  - **🎨 Modernización Visual y Estética de la Interfaz (v2.0.1 UI Modernization)**:
    - *Paletas de Color de Acento Dinámicas*: 5 temas de acento seleccionables (Cian Neón, Esmeralda Ciber, Azul Cobalto, Amatista y Ámbar Retro) que reconfiguran en caliente todas las utilidades primarias mediante variables CSS dinámicas (`[data-accent]`).
    - *Editor Studio tipo IDE*: Canal lateral de numeración de líneas sincronizado al desplazamiento vertical (`gutter`), insignia de detección sintáctica (`JSON Wazuh`, `JSON`, `XML / HTML`, `LOG / SYSLOG`, `TEXTO PLANO`), telemetría en tiempo real (líneas, caracteres, KB) y feedback de confirmación animado al copiar (`✓ ¡Copiado!`).
    - *Barra de Distribución Categórica en el Escáner*: Segmentación horizontal de hallazgos inspirada en la barra de lenguajes de GitHub, agrupada por categorías semánticas (Red 🌐, Identidad 🪪, Sistemas 🖥️ y Contacto/Claves 💳) con insignias cromáticas e iconos contextuales en la tabla.
    - *Acabado Fluent y Frosted Acrylic Cards*: Tarjetas con profundidad y relieve sutil (`frosted-card`), e iluminación dinámica con borde resplandeciente (`pulse-glow`) en el área de arrastrar y soltar (*Drag & Drop*).
    - *Barra de Estado Modular Segmentada*: Pie de ventana transformado en cápsulas modulares tipo VS Code / JetBrains que reportan el estado en vivo de la bóveda, arquitectura Zero-Knowledge, formato sintáctico activo, rendimiento del procesador, privacidad y versión.
- **📄 Soporte Nativo de Flujos Multi-Alerta NDJSON (*JSON Lines*)**:
  - Detección, procesamiento y desofuscación integral de flujos con múltiples objetos JSON consecutivos (formato estándar de logs Wazuh `/var/ossec/logs/alerts/alerts.json`), extrayendo mapeos contextuales de todo el flujo y reconstruyendo el formato línea por línea con validación sintáctica completa.
  - Flujo de trabajo ágil en el Escáner: notificaciones no bloqueantes en línea y mantenimiento del panel de texto abierto si se obtienen cero detecciones.

### Mejorado
- **📦 Actualización de Infraestructura CI/CD en GitHub Actions**:
  - Actualización de `actions/checkout` y `actions/setup-node` a **v5** en todos los flujos de integración continua (`ci.yml`, `release.yml`, `release-cli.yml`, `ci-release-builds.yml`), eliminando advertencias de obsolescencia y adaptándose a entornos Node.js 24.
- **🧪 Cobertura de Pruebas Unitarias y de Integración**:
  - Nuevas pruebas de ciclo completo para eventos de alerta Wazuh, eventos genéricos de Windows / Sysmon (`winlog.event_data`) y verificación de comportamiento en documentos de negocio, con validación de reversibilidad biyectiva al 100%.

## [2.0.0] - 2026-10-12
*Lanzamiento oficial de LexiShield 2.0.0: Interfaz gráfica de escritorio nativa (Tauri v2 + Svelte), arquitectura Zero-Knowledge y distribución multiplataforma unificada (CLI + GUI).*

### Añadido
- **🖥️ LexiShield GUI (Tauri v2 + Svelte 4 + TailwindCSS)**: Aplicación de escritorio nativa multiplataforma (Linux, Windows, macOS) para anonimización visual, auditoría y gestión de tokens sensibles.
- **✨ Studio para Inteligencia Artificial y Documentos**:
  - Sanitización contextual con preservación de formato estructurado (`JSON`, `XML`, `Logs`, `Markdown`, `Texto plano`).
  - Integración nativa con Pandoc para conversión a Markdown estructurado (.md), optimizando el consumo de tokens en LLMs.
  - Flujo de desofuscación biyectiva 1:1 para restaurar respuestas generadas por cualquier modelo de IA (ChatGPT, Claude, Gemini, IAs locales).
- **🔍 Escáner Preventivo de Fugas**: Auditoría pasiva de archivos individuales o directorios masivos con respeto nativo a `.gitignore` y `.lexiignore`, y telemetría de avance en vivo.
- **📑 Pares de Tokens Biyectivos**: Gestión interactiva del diccionario de correspondencias, soporte para añadir pares personalizados, marcar tokens a ignorar (`=`) y restauración rápida desde copias de seguridad `.bak`.
- **🗄️ Bóvedas Lexi y Copias Bzip2**: Contenedores cifrados `.lexi` protegidos con contraseña maestra (*Argon2id + ChaCha20-Poly1305*), con creador de copias de seguridad comprimidas en Bzip2 y opcionalmente cifradas en AES-256.
- **📋 Portapapeles Inteligente (Watch Mode)**:
  - Monitorización reactiva con transformación automática en segundo plano (`Ctrl+C` / `Cmd+C`).
  - Notificación explícita de *"0 tokens confidenciales detectados"* cuando el texto no contiene secretos.
  - Vista previa comparativa en tiempo real entre el texto capturado y el resultado transformado.
  - Vaciado seguro manual o automático temporizado para evitar persistencia de secretos en memoria del sistema operativo.
- **📘 Sistema de Ayuda Contextual y Onboarding Criptográfico**:
  - Botones dedicados `❔ Ayuda` en todas las pestañas con manual interactivo navegable.
  - Tarjetas de primer uso explicativas y descartables con memoria local (`localStorage`).
  - Diálogo formativo sobre la necesidad de contraseña obligatoria bajo el principio de Cero Conocimiento (*Zero-Knowledge Architecture*).
- **🎨 Accesibilidad y Ergonomía Visual**:
  - Soporte completo de Modo Claro y Modo Oscuro con paleta de alto contraste.
  - Indicadores visuales y accesibilidad W3C en componentes y modales (0 advertencias en compilación).
  - Registro de iconos nativos en Linux (Wayland y X11 vía `app_id`), Windows y macOS.
- **🚀 Publicación Asistida Multiplataforma**: Scripts [`publicar_version.sh`](publicar_version.sh) y [`publicar_version.ps1`](publicar_version.ps1) con menú `--help`, modo simulación `--dry-run`, validaciones de Git y confirmación interactiva.

### Mejorado
- **📦 Distribución CI/CD en GitHub Releases**:
  - El flujo de GitHub Actions compila y adjunta a la vez tanto los paquetes de la GUI (`.msi`, `.deb`, `.rpm`, `.dmg`) como los binarios de consola CLI independientes (`lexishield-windows-amd64.exe`, `lexishield-linux-amd64`, `lexishield-darwin-arm64/amd64`).
- **🔗 Portabilidad de Compilación (bzip2 Estático)**: Activada la característica `static` en la dependencia `bzip2` de `Cargo.toml`, garantizando enlace estático en C sin depender de `libbz2` dinámico en el sistema host.
- **🧹 Higiene del Repositorio y Exclusiones**: Ampliado [`.gitignore`](.gitignore) con exclusiones preventivas para artefactos de frontend (`ui/dist/`), temporales de editores (`*.bak`, `*.tmp`), metadatos de SO y bóvedas de prueba.

### Arreglado
- **Colisión de Recursos en Windows (MSVC)**: Resuelto el error `CVTRES : fatal error CVT1100: duplicate resource` en `link.exe` mediante la desconexión selectiva de `winres` (`DISABLE_WINRES` / `SKIP_WIN_RESOURCE`) durante las compilaciones de Tauri.
- **Aislamiento en Vagrant**: Optimizado [`compilar.sh`](compilar.sh) para aislar la compilación de frontend en `/tmp`, evitando cuellos de botella de I/O en carpetas compartidas `vboxsf`.

## [2.0.0-alpha.2] - 2026-10-05
*Hito de motor documental Office OpenXML y consolidación de infraestructura.*

### Añadido
- **Soporte para Ficheros Office**: Nuevo adaptador especializado (`office_adapter.rs`) para procesar `.docx`, `.xlsx` y `.pptx`. Habilita la lectura del contenedor, ofuscación y reempaquetado sin alterar el esquema XML (mapeo biyectivo estricto).
- **Especificaciones Técnicas**: Creación del documento base `docs/specs.md` para trazar la ruta arquitectónica de la versión final.

### Mejorado
- **Pipeline de CI/CD**: Actualización de la infraestructura de compilación continua (GitHub Actions) escalando a Node.js 22 para garantizar compatibilidad a largo plazo de los runners y evitar avisos de obsolescencia.

### Arreglado
- **Integridad del Repositorio**: Purgada la colisión de dependencias (`ui/node_modules`) del control de versiones que bloqueaba la compilación limpia del empaquetador Vite en integración continua.

## [2.0.0-alpha.1] - 2026-10-05
*Hito de modernización de Interfaz Gráfica (GUI) y empaquetado de escritorio.*

### Mejorado
- **Experiencia de Usuario (UI/UX)**: Rediseño completo del frontend (Tauri + Svelte + Tailwind) orientándolo hacia una arquitectura moderna "bento-box", con colores corporativos (cyan/navy).
- **Usabilidad de Escritorio**: Inyección nativa de áreas de arrastre (`data-tauri-drag-region`) en la barra de ventana de la aplicación y transiciones fluidas de estado interactivo.

### Arreglado
- **Empaquetado en Linux (AppImage)**: Corrección crítica del escalado de iconos (generación matemática y automatizada de 32x32 hasta 512x512) previniendo los bloqueos del *bundler* en Tauri.
- **Vagrant FUSE**: Parche de compatibilidad introducido para ejecutar `linuxdeploy` de forma desatendida dentro de contenedores automatizados Vagrant sin requerir FUSE local.

## [1.0.0] - 2026-10-04
*Primer hito estable y oficial del motor CLI de LexiShield con soporte multiplataforma completo.*

### Añadido
- Integración de `mimalloc` y optimizaciones severas para binarios más pequeños (`strip`).
- Sistema de multihilo mediante `rayon` para procesar ficheros masivos y directorios completos.
- Framework de pruebas continuo (Unit tests, fuzz testing y benchmarking con `Criterion`).
- Soporte para reglas dinámicas cargables vía ficheros `.toml` y lectura al estilo `ripgrep` ignorando ocultos/git.
- Pipelines de compilación definitivos (GitHub Actions y GitLab CI).

## [0.5.0] - 2026-10-03
*Hito de evolución de consola interactiva y cifrado.*

### Añadido
- **Bóvedas Encriptadas (Vaults)**: Gestión de mapeos cifrados usando `Argon2id` y `ChaCha20-Poly1305` con comandos `rekey`, `remove` y `delete`.
- **CLI Interactivo**: Interfaz paso a paso con paginación, indicador de progreso (bytes) y omitido selectivo de palabras durante el escaneo.
- **Detectores Avanzados**: Prevención contra colisión de subredes privadas (IPv4), protección robusta contra identificadores JSON, marcas de tiempo y pseudónimos de teléfonos.

### Optimizado
- Mejora de detección de rangos y superposiciones de datos a tiempo O(log N).
- Previsto el salto inteligente sobre ficheros binarios y comprimidos.

## [0.1.0] - 2026-10-02
*Nacimiento del proyecto en Rust.*

### Añadido
- Reesctritura e inicialización del proyecto (porting original) de Python a un motor Rust ultra-rápido.
- CLI básico con integración nativa al portapapeles y modo *watch*.
- Sistema de compilación cruzada aislado usando Vagrant (Ubuntu, macOS, Windows).
- Integración de iconos nativos e información (metadata PE) en ejecutables de Windows.
- División técnica de la documentación corporativa y arquitectónica (`docs/`).
