# Diagramas Mermaid: Detectores (`src/detectors/`)

## 1. Orquestador de Detectores (`src/detectors/mod.rs`)

```mermaid
flowchart TD
    A["DetectorRegistry::scan_text(text)"] --> B["Ejecutar detectores habilitados en config"]
    B --> C["IdentityDetector"]
    B --> D["NetworkDetector"]
    B --> E["O365Detector"]
    B --> F["GuidDetector"]
    B --> G["WindowsSid / LogonId / HexId"]
    B --> H["SecretKeyDetector & FilePathDetector"]
    B --> I["CustomRegexDetector"]
    C & D & E & F & G & H & I --> J["dedup_non_overlapping(matches)"]
    J --> K["Filtrar stopwords y falsos positivos"]
    K --> L["Generar seudónimo determinista por DetectorType"]
```

---

## 2. Detectores Individuales

### `identity.rs` (`IdentityDetector`)
```mermaid
flowchart TD
    A["IdentityDetector::find_matches(text)"] --> B["Emails, Teléfonos, DNI/NIE, IBAN, Tarjetas, Nombres"]
    B --> C["Validar dígitos de control (DNI/NIE/Luhn/IBAN)"]
    C --> D["Descartar si forma parte de SID Windows o timestamp JSON"]
    D --> E["generate_pseudonym(): formato sintético coherente"]
```

### `network.rs` (`NetworkDetector`)
```mermaid
flowchart TD
    A["NetworkDetector::find_matches(text)"] --> B["IPv4, IPv6, CIDR, MAC, URLs, FQDN"]
    B --> C["Excluir máscaras de subred contiguas y 0.0.0.0"]
    C --> D["generate_pseudonym(): IP privada/reservada o dominio sintético"]
```

### `o365.rs` (`O365Detector`) y `guid.rs` (`GuidDetector`)
```mermaid
flowchart TD
    A["O365Detector / GuidDetector"] --> B["Detectar Tenant IDs, Object IDs y UUID/GUID v1-v5"]
    B --> C["Preservar formato con o sin llaves/guiones"]
    C --> D["generate_pseudonym(): UUIDv4 sintético determinista"]
```

### `windows.rs` (`WindowsSidDetector`, `WindowsLogonIdDetector`, `WindowsHexIdDetector`)
```mermaid
flowchart TD
    A["Windows Detectors"] --> B["SIDs (S-1-5-21-...)"]
    A --> C["Logon IDs (0x...)"]
    A --> D["Hex IDs de eventos Windows"]
    B & C & D --> E["generate_pseudonym(): preserva prefijo y estructura"]
```

### `secrets_and_paths.rs` (`SecretKeyDetector`, `FilePathDetector`)
```mermaid
flowchart TD
    A["FilePathDetector::find_matches(text)"] --> B["WINDOWS_PATH_REGEX (excluye comillas tipográficas y espacios finales)"]
    A --> C["UNIX_AND_WEB_PATH_REGEX (excluye '://' y '</')"]
    B --> D["Recortar '.' final y comprobar is_generic_os_path()"]
    C --> D
    D --> E["dedup_non_overlapping() -> FilePath"]
    F["SecretKeyDetector"] --> G["Detectar claves API, tokens, web.config <add key=...>"]
```

### `custom.rs` (`CustomRegexDetector`)
```mermaid
flowchart TD
    A["CustomRegexDetector::new(rules)"] --> B["Compilar regex con límites de tamaño/DFA (anti-ReDoS)"]
    B --> C["find_matches(text) -> Custom(nombre_regla)"]
    C --> D["generate_pseudonym(): prefijo personalizado + hash corto"]
```

