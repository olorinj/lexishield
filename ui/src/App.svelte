<script>
  import { onMount, onDestroy, tick } from "svelte";
  import { fade, slide } from "svelte/transition";
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { listen } from "@tauri-apps/api/event";
  import { locale, t } from "./i18n";
  import packageInfo from "../package.json";
  import ConfirmModal from "./lib/components/ConfirmModal.svelte";
  import GlobalToast from "./lib/components/GlobalToast.svelte";
  import {
    countLines,
    formatByteSizeKB,
    buildGutterText,
    detectInputFormat
  } from "./lib/editorMetrics";

  const appVersion = packageInfo.version || "3.1.0";

  // Función auxiliar de traducción con fallback al catálogo activo
  function tr(key) {
    return $t ? $t(key) : key;
  }

  // Toast global accesible (sustituye a notifyAlert() bloqueante)
  let globalToast = null;
  let globalToastTimer = null;
  function notifyAlert(message, type = "error") {
    if (globalToastTimer) clearTimeout(globalToastTimer);
    globalToast = { message: String(message), type };
    globalToastTimer = setTimeout(() => {
      globalToast = null;
      globalToastTimer = null;
    }, 6000);
  }

  // Modal de confirmación accesible (sustituye a confirm() bloqueante)
  let confirmState = { open: false, title: "", message: "", danger: true, resolve: null };
  function askConfirm(message, { title = "", danger = true } = {}) {
    return new Promise((resolve) => {
      confirmState = { open: true, title, message: String(message), danger, resolve };
    });
  }
  function resolveConfirm(accepted) {
    const fn = confirmState.resolve;
    confirmState = { open: false, title: "", message: "", danger: true, resolve: null };
    if (fn) fn(accepted);
  }

  // Sincronizar título de ventana y etiquetas del tray con el idioma activo (modo oración)
  $: if ($t && $locale) {
    const winTitle = $t("app.window_title");
    if (winTitle && winTitle !== "app.window_title") {
      if (typeof document !== "undefined") document.title = winTitle;
      invokeTauri("set_window_title", { title: winTitle }).catch(() => {});
    }
    const showLbl = $locale === "es" ? "Mostrar LexiShield" : "Show LexiShield";
    const quitLbl = $locale === "es" ? "Salir de LexiShield" : "Quit LexiShield";
    invokeTauri("update_tray_labels", { showLabel: showLbl, quitLabel: quitLbl }).catch(() => {});
  }

  function getPathBaseName(p) {
    if (!p) return "";
    return p.split(/[/\\]/).filter(Boolean).pop() || p;
  }

  // Control de Tema Claro / Oscuro
  let darkMode = true;

  // Control de Pestañas Activas
  let activeTab = "studio"; // "studio" | "pairs" | "vaults" | "watch" | "config"

  // Configuración de la Aplicación y Ergonomía
  let appConfig = {
    general: {
      language: "en",
      encoded_payload_mode: "reencode",
      merge_encoded_chunks: false,
    },
    gui: {
      default_tab: "studio",
      show_cli_dock: true,
      studio_paste_encoded_mode: "clear",
      tabs: {
        show_studio: true,
        show_pairs: true,
        show_vaults: true,
        show_watch: true,
      },
      clipboard: {
        notification_type: "toast",
        auto_clear_enabled: false,
        auto_clear_seconds: 5,
      },
      file_selection_mode: "ambos",
      close_to_tray: true,
      close_action: "tray",
      minimize_to_tray: false,
      output_suffix: ".protegido",
      font_size: "medium",
      privacy_blur: false,
      show_token_badges: true,
      auto_lock_minutes: 0,
      theme: "system",
      accent_color: "cyan",
    },
  };

  let inputGutterEl;
  let outputGutterEl;
  let copiedOutputFlash = false;
  let deobfuscateSuccessFlash = false;

  $: fileSelectionMode = appConfig?.gui?.file_selection_mode || "ambos";
  $: allowDragDrop = fileSelectionMode === "ambos" || fileSelectionMode === "arrastrar";
  $: showFileButtons = fileSelectionMode === "ambos" || fileSelectionMode === "botones";
  $: copySuffix = appConfig?.gui?.output_suffix || ".protegido";
  $: privacyBlur = appConfig?.gui?.privacy_blur || false;
  $: showTokenBadges = appConfig?.gui?.show_token_badges !== undefined ? appConfig.gui.show_token_badges : true;
  $: editorFontSizeClass =
    appConfig?.gui?.font_size === "small"
      ? "text-[11px]"
      : appConfig?.gui?.font_size === "large"
      ? "text-sm"
      : "text-xs";

  $: inputLinesCount = countLines(inputText);
  $: outputLinesCount = countLines(outputText);
  $: inputCharCount = inputText.length;
  $: outputCharCount = outputText.length;
  $: inputSizeKB = formatByteSizeKB(inputText);
  $: outputSizeKB = formatByteSizeKB(outputText);
  $: inputGutterText = buildGutterText(inputLinesCount);
  $: outputGutterText = buildGutterText(outputLinesCount);

  $: detectedInputFormat = detectInputFormat(
    inputText,
    selectedFormat,
    $t ? $t("studio.format_plain") : "PLAIN TEXT"
  );

  // Acción Svelte para autofoco confiable con reintentos para WebViews
  function autofocus(node, enabled = true) {
    if (!enabled) return;
    const focusAndSelect = () => {
      try {
        if (document.activeElement !== node) {
          node.focus();
        }
        if (typeof node.select === "function") {
          node.select();
        }
      } catch (err) {
        // ignore
      }
    };

    focusAndSelect();
    const t1 = setTimeout(focusAndSelect, 50);
    const t2 = setTimeout(focusAndSelect, 150);
    const t3 = setTimeout(focusAndSelect, 300);

    return {
      destroy() {
        clearTimeout(t1);
        clearTimeout(t2);
        clearTimeout(t3);
      },
    };
  }

  function getDetectorName(dt) {
    if (!dt) return "Token";
    if (typeof dt === "string") return dt;
    if (typeof dt === "object") {
      if (dt.Custom) return dt.Custom;
      const keys = Object.keys(dt);
      if (keys.length > 0) return String(dt[keys[0]] || keys[0]);
    }
    return String(dt);
  }

  function getDetectorCategory(detectorType) {
    const name = getDetectorName(detectorType);
    const dt = name.toLowerCase();
    if (dt.includes("ip") || dt.includes("mac") || dt.includes("domain") || dt.includes("url") || dt.includes("host") || dt.includes("red") || dt.includes("server")) {
      return { id: "network", name: tr("categories.network"), icon: "🌐", color: "bg-blue-500", text: "text-blue-500", border: "border-blue-500/30", bgBadge: "bg-blue-500/10" };
    }
    if (dt.includes("dni") || dt.includes("nie") || dt.includes("user") || dt.includes("usuario") || dt.includes("nombre") || dt.includes("person") || dt.includes("name") || dt.includes("ident") || dt.includes("sid") || dt.includes("email") || dt.includes("logon")) {
      return { id: "identity", name: tr("categories.identity"), icon: "🪪", color: "bg-purple-500", text: "text-purple-500", border: "border-purple-500/30", bgBadge: "bg-purple-500/10" };
    }
    if (dt.includes("path") || dt.includes("ruta") || dt.includes("file") || dt.includes("sistema") || dt.includes("sys") || dt.includes("process") || dt.includes("guid") || dt.includes("uuid") || dt.includes("hex") || dt.includes("id")) {
      return { id: "systems", name: tr("categories.systems"), icon: "🖥️", color: "bg-emerald-500", text: "text-emerald-500", border: "border-emerald-500/30", bgBadge: "bg-emerald-500/10" };
    }
    return { id: "keys", name: tr("categories.keys"), icon: "💳", color: "bg-amber-500", text: "text-amber-500", border: "border-amber-500/30", bgBadge: "bg-amber-500/10" };
  }

  $: visibleDetectedItems = filterItemsByProfile(detectedItems, activeSensitivityProfile);

  $: categoryStats = (() => {
    if (!visibleDetectedItems || visibleDetectedItems.length === 0) return null;
    const counts = { network: 0, identity: 0, systems: 0, keys: 0 };
    for (const item of visibleDetectedItems) {
      const cat = getDetectorCategory(item.detector_type);
      counts[cat.id] = (counts[cat.id] || 0) + 1;
    }
    const total = visibleDetectedItems.length;
    return {
      total,
      red: { count: counts.network, pct: ((counts.network / total) * 100).toFixed(1) },
      identidad: { count: counts.identity, pct: ((counts.identity / total) * 100).toFixed(1) },
      sistemas: { count: counts.systems, pct: ((counts.systems / total) * 100).toFixed(1) },
      claves: { count: counts.keys, pct: ((counts.keys / total) * 100).toFixed(1) },
    };
  })();

  async function copyOutputWithFeedback() {
    if (!outputText) return;
    try {
      await navigator.clipboard.writeText(outputText);
      copiedOutputFlash = true;
      statusMessage = tr("status.copied");
      setTimeout(() => {
        copiedOutputFlash = false;
      }, 2000);
    } catch (e) {
      statusMessage = `${tr("status.copy_error")} ${e}`;
    }
  }

  let copiedInputFlash = false;
  async function copyInputWithFeedback() {
    if (!inputText) return;
    try {
      await navigator.clipboard.writeText(inputText);
      copiedInputFlash = true;
      statusMessage = tr("status.copied_restored");
      setTimeout(() => {
        copiedInputFlash = false;
      }, 2000);
    } catch (e) {
      statusMessage = `${tr("status.copy_error")} ${e}`;
    }
  }

  // Estado del Studio
  let studioSubView = "transform"; // "transform" (Editor Bidireccional) | "audit" (Desglose y Auditoría)
  let inputText = "";
  let outputText = "";
  let isEditingInput = false;
  let isEditingOutput = false;
  let isPastingInput = false;
  let isPastingOutput = false;
  let inputTextAreaEl = null;
  let outputTextAreaEl = null;

  async function focusInputEditor() {
    isEditingInput = true;
    await tick();
    if (inputTextAreaEl) {
      inputTextAreaEl.focus();
    }
  }

  async function focusOutputEditor() {
    isEditingOutput = true;
    await tick();
    if (outputTextAreaEl) {
      outputTextAreaEl.focus();
    }
  }

  async function selectMarkdownViewMode() {
    studioUnifiedViewMode = "markdown";
    if (inputText.trim()) {
      await handleObfuscate();
    }
  }
  let selectedFormat = "auto";
  let vaultPath = "";
  let password = "";
  let loading = false;
  let statusMessage = "";
  $: if (!statusMessage && $t) {
    statusMessage = $t("status.ready");
  }
  let lastReport = null;
  let vaultMappings = [];
  let showPartialMatchModal = false;
  let partialMatchCandidates = [];
  let applyingPartialMatches = false;
  const PAIRS_CHUNK_SIZE = 100;
  let pairsRenderLimit = PAIRS_CHUNK_SIZE;
  // Caché estrictamente en memoria RAM para compilación de regex de resaltado (sin escritura en disco)
  const highlightCacheRam = {
    protected: { vaultRef: null, detectedRef: null, customRef: null, map: null, regex: null },
    clear: { vaultRef: null, detectedRef: null, customRef: null, map: null, regex: null }
  };
  let studioDirection = "obfuscate";
  let studioDragTarget = "deobfuscated";
  let rawEncodedPasteBuffer = "";
  let encodedPasteResult = null;
  let studioEncodedViewMode = "clear";

  function applyStudioEncodedViewMode(mode) {
    studioEncodedViewMode = mode;
    if (!encodedPasteResult || !rawEncodedPasteBuffer) return;
    if (mode === "reencode") {
      inputText = rawEncodedPasteBuffer;
      statusMessage = tr("status.view_reencode");
    } else if (mode === "merge" && encodedPasteResult.merged_chunks_text) {
      inputText = encodedPasteResult.merged_chunks_text;
      statusMessage = `${tr("status.view_merge")} (${encodedPasteResult.multipart_groups_merged} ${tr("status.groups_unit")})`;
    } else {
      inputText = encodedPasteResult.expanded_text;
      statusMessage = `${tr("status.view_clear")} (${encodedPasteResult.blocks_decoded} ${tr("status.blocks_unit")})`;
    }
    isEditingInput = false;
  }

  function toggleStudioDirection() {
    studioDirection = studioDirection === "obfuscate" ? "deobfuscate" : "obfuscate";
    statusMessage = studioDirection === "obfuscate"
      ? tr("status.direction_protect")
      : tr("status.direction_restore");
  }

  // Opciones de Protección
  let copyMode = true; // Por defecto guardar en copia sufijada
  let cleanCache = false;
  let hasPandoc = false;
  let exportMarkdown = false;

  // Estado del Escáner y Drag & Drop
  let detectedItems = [];
  let auditSummary = null;
  let recursiveScan = false;
  let noGitIgnoreScan = true;
  let isScanningDirectory = false;
  let showTextScanPanel = false;
  let textToAudit = "";
  let isDragging = false;
  let unlistenDragDrop = null;
  let scanCurrentFile = "";
  let scanFilesCount = 0;
  let scanFilesIgnored = 0;
  let scanEntitiesCount = 0;
  let scanPollTimer = null;

  // Estado de la Pestaña Pares de Sustitución / Tokens
  let pairsSelectedVault = "";
  let pairSearch = "";
  let pairTypeFilter = "all";
  let pairVisibilityFilter = "all"; // "all" | "protected" | "ignored"
  let pairSortKey = null; // null | "type" | "original" | "protected"
  let pairSortDir = "asc"; // "asc" | "desc"

  function togglePairSort(key) {
    if (pairSortKey === key) {
      if (pairSortDir === "asc") {
        pairSortDir = "desc";
      } else {
        pairSortKey = null;
        pairSortDir = "asc";
      }
    } else {
      pairSortKey = key;
      pairSortDir = "asc";
    }
  }

  function hasDuplicatePseudonym(original, pseudonym) {
    const trimmed = pseudonym.trim();
    if (!trimmed || trimmed === "=") return false;
    return vaultMappings.some(
      (m) => m.original !== original && !(m.omitted || m.pseudonym === "=") && m.pseudonym === trimmed
    );
  }
  let showAddPairModal = false;
  let newPairOriginal = "";
  let newPairPseudo = "";
  let newPairType = "Auto";
  let newPairManualOverride = "";
  let newPairPseudoManuallyEdited = false;
  let newPairDetectionConfirmed = false;
  let selectedPairKeys = [];
  let editingPairOriginal = null;
  let editingPairPseudo = "";

  // Estado de Aprendizaje de Detectores (Zero-PII) y Envío a GitHub
  const GITHUB_REPO_ISSUES_NEW = "https://github.com/olorinj/lexishield/issues/new";
  let detectorLearningStore = { schema_version: 1, app_version: appVersion, os_family: "linux", rules: [] };
  let detectorLearningPath = "";
  let showLearningReviewModal = false;
  let selectedLearningSkeletons = [];
  let learningCopiedFlash = false;

  // Estado de la Pestaña Bóvedas Lexi y Backups
  let allVaultsList = [];
  let showCreateVaultModal = false;
  let newVaultName = "";
  let newVaultPassword = "";
  let showRenameVaultModal = false;
  let renameOldVaultName = "";
  let renameNewVaultName = "";
  let showVaultPasswordModal = false;
  let vaultPasswordTarget = null;
  let vaultCurrentPassword = "";
  let vaultNewPassword = "";
  let vaultConfirmPassword = "";
  let vaultPasswordError = "";
  let changingVaultPassword = false;
  let showBackupModal = false;
  let backupPassword = "";
  let backupStatus = "";

  // Estado del Modal de URLs y Dominios Excluidos
  let showIgnoredDomainsModal = false;
  let ignoredDomainsList = [];
  let newIgnoredDomainInput = "";
  let ignoredDomainSearch = "";

  // Estado del Desbloqueo e Inicialización de Bóveda
  let showUnlockModal = false;
  let unlockPassword = "";
  let unlockError = "";
  let unlockTargetVault = "";
  let isVaultEncrypted = false;
  let isVaultUnlocked = false;
  let showInitVaultModal = false;
  let initVaultPassword = "";
  let initVaultTarget = "";

  // Estado del Portapapeles (Watch)
  let watchDirection = "obfuscate";
  let isWatching = false;
  let watchPollInterval = null;
  let lastSeenClipboard = "";
  let clipboardFlash = false;
  let autoClearTimer = null;
  let clipboardEvents = [];
  let clipboardError = null;

  // Estado de Ayuda Contextual y Onboarding
  let activeHelpTab = null; // "studio" | "pairs" | "vaults" | "watch" | "config" | "logs" | "password_why"
  let dismissedTips = JSON.parse(localStorage.getItem("dismissed_tips") || "{}");

  // Estado de Notificación / Modal de Acción Completada
  let actionResultModal = null; // { title: string, message: string, details?: Array<{label: string, value: string}>, type?: "success" | "info" }
  let studioDropModal = null; // { path: string, name: string, isDir: boolean, isReverse: boolean, copyMode: boolean, suffix: string, saveSuffixDefault: boolean, cleanCache: boolean, exportMarkdown: boolean }

  // Notificación Toast flotante para acciones de Studio
  let studioToast = null;
  let studioToastTimer = null;
  function showStudioToast(message, type = "success", copied = false) {
    if (studioToastTimer) clearTimeout(studioToastTimer);
    studioToast = { message, type, copied };
    studioToastTimer = setTimeout(() => {
      studioToast = null;
      studioToastTimer = null;
    }, 4000);
  }

  // Notificación Toast flotante global para interceptación de Portapapeles (Watch)
  let clipboardToast = null;
  let clipboardToastTimer = null;
  function showClipboardToast(message, count = 0, isDeobfuscate = false) {
    if (clipboardToastTimer) clearTimeout(clipboardToastTimer);
    clipboardToast = { message, count, isDeobfuscate };
    clipboardToastTimer = setTimeout(() => {
      clipboardToast = null;
      clipboardToastTimer = null;
    }, 3500);
  }

  // Mejoras Ergonómicas y Funcionales de Studio (v2.1)
  let autoCopyToClipboard = true;
  let sessionHistory = [];
  let showSessionHistoryModal = false;
  let activeSensitivityProfile = localStorage.getItem("sensitivity_profile") || "all"; // "all" | "devops" | "gdpr"
  let showTokenBadges = true;
  let toolbarButtonStyle = localStorage.getItem("toolbar_button_style") || "both"; // "both" | "icons_only" | "text_only"
  let studioUnifiedViewMode = "editor"; // "editor" | "markdown"

  // Estado de Depuración y Logs
  let debugMode = false;
  let showLogsModal = false;
  let debugLogs = [];
  let logFilterLevel = "all";
  let logSearch = "";
  let logPollingInterval = null;

  // Invocador seguro de comandos Tauri
  async function invokeTauri(cmd, args = {}) {
    return await invoke(cmd, args);
  }

  onMount(async () => {
    // 1. Cargar tema
    const savedTheme = localStorage.getItem("theme");
    if (savedTheme) {
      darkMode = savedTheme === "dark";
    } else {
      darkMode = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    }
    updateThemeClass();
    applyAccentFromConfig();

    // 2. Cargar configuración y datos iniciales en paralelo
    await loadSettings();

    // 3. Cargar lista de bóvedas y bóveda inicial
    await Promise.all([
      refreshVaultsList(),
      loadInitialVault(),
      loadDetectorLearning()
    ]);

    // 4. Inicializaciones en segundo plano sin bloquear el arranque de la interfaz
    setTimeout(async () => {
      try {
        hasPandoc = await invokeTauri("check_pandoc_available");
      } catch (e) {
        hasPandoc = false;
      }
    }, 100);

    try {
      debugMode = await invokeTauri("get_debug_mode");
      unlistenScanProgress = await listen("scan-progress", (event) => {
        const payload = event.payload;
        if (payload) {
          scanCurrentFile = payload.current_file;
          scanFilesCount = payload.files_scanned;
          scanEntitiesCount = payload.entities_found;
          if (payload.new_items && payload.new_items.length > 0) {
            detectedItems.push(...payload.new_items);
            detectedItems = detectedItems;
          }
        }
      });
    } catch (err) {
      console.warn("Failed to register Tauri scan-progress listener:", err);
    }

    // 5. Escucha de eventos Drag & Drop de Tauri para arrastrar ficheros o carpetas
    try {
      const webview = getCurrentWebview();
      unlistenDragDrop = await webview.onDragDropEvent(async (event) => {
        if (!allowDragDrop) {
          isDragging = false;
          return;
        }
        if (event.payload.type === "enter" || event.payload.type === "over") {
          isDragging = true;
          if (event.payload.position && typeof window !== "undefined") {
            const clientX = event.payload.position.x / (window.devicePixelRatio || 1);
            if (activeTab === "studio") {
              studioDragTarget = clientX < (window.innerWidth / 2) ? "deobfuscated" : "obfuscated";
            }
          }
        } else if (event.payload.type === "leave") {
          isDragging = false;
        } else if (event.payload.type === "drop") {
          isDragging = false;
          const paths = event.payload.paths;
          if (paths && paths.length > 0) {
            let targetPanel = studioDragTarget;
            if (event.payload.position && typeof window !== "undefined") {
              const clientX = event.payload.position.x / (window.devicePixelRatio || 1);
              if (activeTab === "studio") {
                targetPanel = clientX < (window.innerWidth / 2) ? "deobfuscated" : "obfuscated";
              }
            }
            await handleDroppedPath(paths[0], targetPanel);
          }
        }
      });
    } catch (err) {
      console.warn("Tauri Drag & Drop listener unavailable:", err);
    }

    window.addEventListener("keydown", handleKeydown);
    window.addEventListener("keydown", resetInactivityTimer);
    window.addEventListener("mousemove", handleThrottledMouseMove, { passive: true });
    window.addEventListener("click", resetInactivityTimer);
  });

  let unlistenScanProgress = null;

  onDestroy(() => {
    window.removeEventListener("keydown", handleKeydown);
    window.removeEventListener("keydown", resetInactivityTimer);
    window.removeEventListener("mousemove", handleThrottledMouseMove);
    window.removeEventListener("click", resetInactivityTimer);
    if (inactivityTimer) clearTimeout(inactivityTimer);
    if (globalToastTimer) clearTimeout(globalToastTimer);
    if (unlistenScanProgress) unlistenScanProgress();
    if (unlistenDragDrop) unlistenDragDrop();
    if (scanPollTimer) clearInterval(scanPollTimer);
    if (watchPollInterval) clearInterval(watchPollInterval);
    if (logPollingInterval) clearInterval(logPollingInterval);
    if (autoClearTimer) clearTimeout(autoClearTimer);
  });

  let inactivityTimer = null;
  let lastMouseActivityTs = 0;

  function handleThrottledMouseMove() {
    const now = Date.now();
    if (now - lastMouseActivityTs < 2000) return;
    lastMouseActivityTs = now;
    resetInactivityTimer();
  }

  function resetInactivityTimer() {
    if (inactivityTimer) clearTimeout(inactivityTimer);
    const mins = Number(appConfig?.gui?.auto_lock_minutes) || 0;
    if (mins > 0 && isVaultUnlocked) {
      inactivityTimer = setTimeout(lockSessionByInactivity, mins * 60 * 1000);
    }
  }

  function lockSessionByInactivity() {
    password = "";
    isVaultUnlocked = false;
    inputText = "";
    outputText = "";
    textToAudit = "";
    detectedItems = [];
    if (isVaultEncrypted) {
      unlockTargetVault = vaultPath;
      showUnlockModal = true;
    }
    statusMessage = tr("status.inactivity_locked");
  }

  function handleKeydown(e) {
    if (e.key === "Escape") {
      if (activeHelpTab) {
        closeHelp();
      } else if (actionResultModal) {
        actionResultModal = null;
      } else if (studioDropModal) {
        studioDropModal = null;
      } else if (showSessionHistoryModal) {
        showSessionHistoryModal = false;
      } else if (showLearningReviewModal) {
        showLearningReviewModal = false;
      } else if (showAddPairModal) {
        showAddPairModal = false;
      }
      return;
    }

    // Atajo: Ctrl+Enter o Cmd+Enter para Proteger o Restaurar en Studio
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      if (activeTab === "studio" && studioSubView === "transform" && !loading) {
        e.preventDefault();
        if (studioDirection === "obfuscate") {
          if (inputText.trim()) handleObfuscate();
        } else {
          if (outputText.trim()) handleDeobfuscate();
        }
      }
      return;
    }

    // Atajo: Ctrl+Shift+C para copiar resultado al portapapeles
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.key === "C" || e.key === "c")) {
      if (activeTab === "studio") {
        e.preventDefault();
        if (studioDirection === "obfuscate") {
          copyOutputWithFeedback();
        } else {
          copyInputWithFeedback();
        }
      }
      return;
    }

    // Atajo: Ctrl+Shift+X para alternar sentido de transformación (⇄)
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.key === "X" || e.key === "x")) {
      if (activeTab === "studio") {
        e.preventDefault();
        toggleStudioDirection();
      }
      return;
    }

    // Atajo: Ctrl+Shift+A para auditar texto actual en Studio
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.key === "A" || e.key === "a")) {
      if (activeTab === "studio" && !loading) {
        e.preventDefault();
        scanCurrentStudioText();
      }
      return;
    }

    // Atajo: Ctrl+Shift+L para limpiar ambos paneles con guardado previo en historial
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.key === "L" || e.key === "l")) {
      if (activeTab === "studio") {
        e.preventDefault();
        if (inputText || outputText) {
          pushToSessionHistory("clear");
          inputText = "";
          outputText = "";
          rawEncodedPasteBuffer = "";
          encodedPasteResult = null;
          statusMessage = tr("status.panels_cleared");
        }
      }
      return;
    }

    // Atajo: ? para abrir la ayuda con la pestaña de atajos si no se está escribiendo en un input/textarea
    if (e.key === "?" && !["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement?.tagName)) {
      e.preventDefault();
      openHelp("shortcuts");
    }
  }

  // Funciones Auxiliares para Mejoras de Studio
  function formatRelativeTime(dateObj) {
    if (!dateObj) return "";
    const seconds = Math.floor((new Date() - dateObj) / 1000);
    if (seconds < 60) return tr("common.time_just_now");
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return tr("common.time_min_ago").replace("{n}", String(minutes));
    const hours = Math.floor(minutes / 60);
    return tr("common.time_h_ago").replace("{n}", String(hours));
  }

  function pushToSessionHistory(actionType, reportData = null) {
    if (!inputText.trim() && !outputText.trim()) return;
    const now = new Date();
    const timeStr = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
    sessionHistory = [
      {
        id: Date.now(),
        timestamp: timeStr,
        dateObj: now,
        direction: studioDirection,
        actionType: actionType, // "obfuscate" | "deobfuscate" | "clear"
        inputText: inputText,
        outputText: outputText,
        tokensCount: reportData?.replacements_applied ?? (lastReport?.replacements_applied ?? 0),
        vaultUsed: vaultPath ? getPathBaseName(vaultPath) : tr("header.vault_default")
      },
      ...sessionHistory
    ].slice(0, 10);
  }

  function restoreHistoryItem(item) {
    inputText = item.inputText;
    outputText = item.outputText;
    studioDirection = item.direction;
    studioSubView = "transform";
    showSessionHistoryModal = false;
    statusMessage = `${tr("status.session_restored")} ${item.timestamp}`;
  }

  function filterItemsByProfile(items, profile) {
    if (!items || items.length === 0) return [];
    if (profile === "all") return items;
    if (profile === "devops") {
      return items.filter(it => {
        const cat = getDetectorCategory(it.detector_type);
        return cat.id === "network" || cat.id === "systems";
      });
    }
    if (profile === "gdpr") {
      return items.filter(it => {
        const cat = getDetectorCategory(it.detector_type);
        return cat.id === "identity" || cat.id === "keys";
      });
    }
    return items;
  }

  function escapeHtml(str) {
    if (!str) return "";
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#039;");
  }

  function renderHighlightedTokens(text, isProtected = false, customItems = null) {
    if (!text) return "";

    const mergedDefaultItems = () => {
      const map = new Map();
      for (const m of (vaultMappings || [])) {
        if (m && m.original) map.set(m.original, m);
      }
      for (const d of (detectedItems || [])) {
        if (d && d.original) map.set(d.original, d);
      }
      return Array.from(map.values());
    };

    if (isProtected) {
      const searchList = (customItems && customItems.length > 0) ? customItems : mergedDefaultItems();
      if (!searchList || searchList.length === 0) {
        return escapeHtml(text);
      }

      const cache = highlightCacheRam.protected;
      const isCustom = Boolean(customItems && customItems.length > 0);
      const cacheHit = isCustom
        ? (cache.customRef === customItems && cache.regex)
        : (cache.customRef === null && cache.vaultRef === vaultMappings && cache.detectedRef === detectedItems && cache.regex);

      let pseudoMap = cacheHit ? cache.map : null;
      let combinedRegex = cacheHit ? cache.regex : null;

      if (!cacheHit) {
        // Filtrar términos no vacíos, omitidos y deduplicar por seudónimo
        const terms = [];
        const seen = new Set();
        for (const item of searchList) {
          if (item.omitted || !item.pseudonym || item.pseudonym === "=" || item.pseudonym.trim().length < 2) continue;
          if (!seen.has(item.pseudonym)) {
            seen.add(item.pseudonym);
            terms.push({
              pseudonym: item.pseudonym,
              original: item.original,
              detector_type: item.detector_type
            });
          }
        }

        if (terms.length === 0) {
          return escapeHtml(text);
        }

        // Ordenar de mayor a menor longitud para priorizar coincidencias más específicas
        terms.sort((a, b) => b.pseudonym.length - a.pseudonym.length);

        pseudoMap = new Map();
        const escapedTerms = [];
        for (const t of terms) {
          pseudoMap.set(t.pseudonym, t);
          escapedTerms.push(t.pseudonym.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
        }

        combinedRegex = new RegExp(`(${escapedTerms.join('|')})`, 'g');
        cache.vaultRef = isCustom ? null : vaultMappings;
        cache.detectedRef = isCustom ? null : detectedItems;
        cache.customRef = isCustom ? customItems : null;
        cache.map = pseudoMap;
        cache.regex = combinedRegex;
      }

      combinedRegex.lastIndex = 0;
      let result = "";
      let lastIdx = 0;
      let match;

      while ((match = combinedRegex.exec(text)) !== null) {
        if (match[0].length === 0) {
          combinedRegex.lastIndex++;
          continue;
        }
        if (match.index > lastIdx) {
          result += escapeHtml(text.slice(lastIdx, match.index));
        }
        const matchedStr = match[0];
        const itemInfo = pseudoMap.get(matchedStr);
        const detType = itemInfo?.detector_type || "Token";
        const cat = getDetectorCategory(detType);
        const origTooltip = itemInfo?.original ? `${tr("studio.badge_original_tooltip")}: ${itemInfo.original} (${cat.name})` : `${tr("studio.badge_protected_tooltip")} (${cat.name})`;
        result += `<mark class="inline-flex items-center gap-0.5 px-1 py-0.5 rounded font-mono font-bold text-[11px] ${cat.bgBadge} ${cat.text} border ${cat.border} shadow-xs align-baseline cursor-help" title="${escapeHtml(origTooltip)}">${escapeHtml(matchedStr)}</mark>`;
        lastIdx = combinedRegex.lastIndex;
      }

      if (lastIdx < text.length) {
        result += escapeHtml(text.slice(lastIdx));
      }

      return result;
    }

    // Para texto claro: búsqueda exacta en una sola pasada lineal sobre el string bruto original (con caché en RAM)
    const knownItems = (customItems && customItems.length > 0) ? customItems : mergedDefaultItems();
    if (!knownItems || knownItems.length === 0) {
      return escapeHtml(text);
    }

    const cache = highlightCacheRam.clear;
    const isCustom = Boolean(customItems && customItems.length > 0);
    const cacheHit = isCustom
      ? (cache.customRef === customItems && cache.regex)
      : (cache.customRef === null && cache.vaultRef === vaultMappings && cache.detectedRef === detectedItems && cache.regex);

    let termMap = cacheHit ? cache.map : null;
    let combinedRegex = cacheHit ? cache.regex : null;

    if (!cacheHit) {
      // Filtrar términos no vacíos, omitidos y deduplicar
      const terms = [];
      const seen = new Set();
      for (const item of knownItems) {
        if (item.omitted || item.pseudonym === "=" || !item.original || item.original.trim().length < 2) continue;
        if (!seen.has(item.original)) {
          seen.add(item.original);
          terms.push({
            original: item.original,
            detector_type: item.detector_type
          });
        }
      }

      if (terms.length === 0) {
        return escapeHtml(text);
      }

      // Ordenar de mayor a menor longitud para priorizar coincidencias más específicas
      terms.sort((a, b) => b.original.length - a.original.length);

      termMap = new Map();
      const escapedTerms = [];
      for (const t of terms) {
        termMap.set(t.original, t.detector_type);
        const esc = t.original.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        escapedTerms.push(esc);
        // Si el término original contiene puntos pero no barras invertidas (ej: 10.155.69.21),
        // admitir también la variante escapada (ej: 10\.155\.69\.21) típica en expresiones regulares
        if (t.original.includes('.') && !t.original.includes('\\')) {
          const variantEsc = esc.replace(/\\\./g, '(?:\\\\\\.|\\.)');
          if (variantEsc !== esc) {
            escapedTerms.push(variantEsc);
          }
        }
      }

      combinedRegex = new RegExp(`(${escapedTerms.join('|')})`, 'g');
      cache.vaultRef = isCustom ? null : vaultMappings;
      cache.detectedRef = isCustom ? null : detectedItems;
      cache.customRef = isCustom ? customItems : null;
      cache.map = termMap;
      cache.regex = combinedRegex;
    }

    combinedRegex.lastIndex = 0;
    let result = "";
    let lastIdx = 0;
    let match;

    while ((match = combinedRegex.exec(text)) !== null) {
      if (match[0].length === 0) {
        combinedRegex.lastIndex++;
        continue;
      }
      if (match.index > lastIdx) {
        result += escapeHtml(text.slice(lastIdx, match.index));
      }
      const matchedStr = match[0];
      const unescapedMatch = matchedStr.replace(/\\/g, '');
      const detType = termMap.get(matchedStr) || termMap.get(unescapedMatch) || "Token";
      const cat = getDetectorCategory(detType);
      const title = `${tr("studio.badge_detected_as")} ${cat.name} (${getDetectorName(detType)})`;
      result += `<mark class="inline-flex items-center gap-0.5 px-1 py-0.5 rounded font-mono font-bold text-[11px] ${cat.bgBadge} ${cat.text} border ${cat.border} shadow-xs align-baseline cursor-help" title="${escapeHtml(title)}">${escapeHtml(matchedStr)}</mark>`;
      lastIdx = combinedRegex.lastIndex;
    }

    if (lastIdx < text.length) {
      result += escapeHtml(text.slice(lastIdx));
    }

    return result;
  }

  $: activeHighlightMappings = (() => {
    const map = new Map();
    for (const m of (vaultMappings || [])) {
      if (m && m.original) map.set(m.original, m);
    }
    for (const d of (detectedItems || [])) {
      if (d && d.original) map.set(d.original, d);
    }
    return Array.from(map.values());
  })();

  $: highlightedInputHtml = renderHighlightedTokens(inputText, false, activeHighlightMappings);
  $: highlightedOutputHtml = renderHighlightedTokens(outputText, true, activeHighlightMappings);

  function renderMarkdownPreview(rawText) {
    if (!rawText) return `<p class='text-slate-400 italic text-xs'>${escapeHtml(tr("studio.no_markdown_preview"))}</p>`;
    let escaped = rawText
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");

    escaped = escaped.replace(/```([a-zA-Z0-9_-]*)\n([\s\S]*?)```/g, (match, lang, code) => {
      return `<pre class="my-2.5 p-3 bg-slate-900 dark:bg-slate-950 text-slate-100 rounded-xl font-mono text-xs overflow-x-auto border border-slate-700 dark:border-white/10"><code>${code.trim()}</code></pre>`;
    });

    escaped = escaped.replace(/`([^`]+)`/g, '<code class="px-1.5 py-0.5 rounded bg-slate-200 dark:bg-white/10 text-primary-600 dark:text-primary-300 font-mono text-xs">$1</code>');
    escaped = escaped.replace(/^### (.*$)/gim, '<h3 class="text-sm font-bold text-slate-900 dark:text-white mt-3 mb-1">$1</h3>');
    escaped = escaped.replace(/^## (.*$)/gim, '<h2 class="text-base font-bold text-slate-900 dark:text-white mt-4 mb-1.5 pb-1 border-b border-slate-200 dark:border-white/10">$1</h2>');
    escaped = escaped.replace(/^# (.*$)/gim, '<h1 class="text-lg font-extrabold text-slate-900 dark:text-white mt-4 mb-2 pb-1.5 border-b border-slate-300 dark:border-white/15">$1</h1>');
    escaped = escaped.replace(/^\> (.*$)/gim, '<blockquote class="my-2 pl-3 border-l-4 border-primary-500 text-slate-600 dark:text-slate-300 italic text-xs">$1</blockquote>');
    escaped = escaped.replace(/\*\*([^*]+)\*\*/g, '<strong class="font-bold text-slate-900 dark:text-white">$1</strong>');
    escaped = escaped.replace(/\*([^*]+)\*/g, '<em class="italic">$1</em>');
    escaped = escaped.replace(/^[\*\-] (.*$)/gim, '<li class="ml-4 list-disc text-xs text-slate-700 dark:text-slate-300 my-0.5">$1</li>');
    escaped = escaped.replace(/\n\n/g, '<br/><br/>').replace(/\n/g, '<br/>');

    escaped = escaped.replace(/&lt;([A-Za-z0-9_]+)&gt;/g, (match, tokenName) => {
      const cat = getDetectorCategory(tokenName);
      return `<mark class="inline-flex items-center gap-1 px-1.5 py-0.2 rounded font-mono font-bold text-[11px] ${cat.bgBadge} ${cat.text} border ${cat.border} shadow-xs" title="${escapeHtml(tr("studio.badge_protected_tooltip"))} &lt;${tokenName}&gt;">&lt;${tokenName}&gt;</mark>`;
    });

    return escaped;
  }

  function applyThemeFromConfig() {
    const t = appConfig?.gui?.theme || "system";
    if (t === "dark") {
      darkMode = true;
    } else if (t === "light") {
      darkMode = false;
    } else {
      darkMode = window.matchMedia("(prefers-color-scheme: dark)").matches;
    }
    updateThemeClass();
  }

  function applyAccentFromConfig() {
    const c = appConfig?.gui?.accent_color || "cyan";
    document.documentElement.setAttribute("data-accent", c);
  }

  function toggleTheme() {
    darkMode = !darkMode;
    appConfig.gui.theme = darkMode ? "dark" : "light";
    localStorage.setItem("theme", appConfig.gui.theme);
    updateThemeClass();
    saveSettings();
  }

  function toggleTokenBadges() {
    if (!appConfig.gui) appConfig.gui = {};
    showTokenBadges = !showTokenBadges;
    appConfig.gui.show_token_badges = showTokenBadges;
    saveSettings();
  }

  function openHelp(tabKey) {
    activeHelpTab = tabKey;
  }

  function closeHelp() {
    activeHelpTab = null;
  }

  function dismissTip(tabKey) {
    dismissedTips[tabKey] = true;
    localStorage.setItem("dismissed_tips", JSON.stringify(dismissedTips));
  }

  function updateThemeClass() {
    if (darkMode) {
      document.documentElement.classList.add("dark");
    } else {
      document.documentElement.classList.remove("dark");
    }
  }

  async function loadSettings() {
    try {
      const cfg = await invokeTauri("get_app_settings");
      if (cfg && cfg.gui) {
        if (!["ambos", "arrastrar", "botones"].includes(cfg.gui.file_selection_mode)) {
          cfg.gui.file_selection_mode = "ambos";
        }
        if (!["tray", "close"].includes(cfg.gui.close_action)) {
          cfg.gui.close_action = cfg.gui.close_to_tray === false ? "close" : "tray";
        }
        cfg.gui.close_to_tray = (cfg.gui.close_action === "tray");
        if (cfg.gui.minimize_to_tray === undefined) {
          cfg.gui.minimize_to_tray = false;
        }
        if (!cfg.gui.output_suffix) {
          cfg.gui.output_suffix = ".protegido";
        }
        if (!["small", "medium", "large"].includes(cfg.gui.font_size)) {
          cfg.gui.font_size = "medium";
        }
        if (!["system", "dark", "light"].includes(cfg.gui.theme)) {
          cfg.gui.theme = "system";
        }
        if (!["cyan", "emerald", "cobalt", "purple", "amber"].includes(cfg.gui.accent_color)) {
          cfg.gui.accent_color = "cyan";
        }
        if (cfg.gui.show_token_badges === undefined) {
          cfg.gui.show_token_badges = true;
        }
        if (!["clear", "merge", "reencode"].includes(cfg.gui.studio_paste_encoded_mode)) {
          cfg.gui.studio_paste_encoded_mode = "clear";
        }
        studioEncodedViewMode = cfg.gui.studio_paste_encoded_mode;
        showTokenBadges = cfg.gui.show_token_badges;
        if (cfg.ignore) {
          if (cfg.ignore.ignore_netmasks === undefined) {
            cfg.ignore.ignore_netmasks = true;
          }
          if (!Array.isArray(cfg.ignore.ignored_domains)) {
            cfg.ignore.ignored_domains = [];
          }
        } else {
          cfg.ignore = {
            ignore_netmasks: true,
            ignored_directories: [],
            ignored_extensions: [],
            ignored_domains: [],
          };
        }
        appConfig = cfg;
        if (cfg.general && cfg.general.language) {
          $locale = cfg.general.language;
        }
        applyThemeFromConfig();
        applyAccentFromConfig();
        if (cfg.gui.default_tab && cfg.gui.tabs[`show_${cfg.gui.default_tab}`] !== false) {
          activeTab = cfg.gui.default_tab;
        }
      }
    } catch (e) {
      console.warn("Failed to load configuration:", e);
    }
  }

  async function saveSettings() {
    try {
      if (!["ambos", "arrastrar", "botones"].includes(appConfig?.gui?.file_selection_mode)) {
        appConfig.gui.file_selection_mode = "ambos";
      }
      if (!appConfig?.gui?.output_suffix) {
        appConfig.gui.output_suffix = ".protegido";
      }
      if (!["small", "medium", "large"].includes(appConfig?.gui?.font_size)) {
        appConfig.gui.font_size = "medium";
      }
      if (!["system", "dark", "light"].includes(appConfig?.gui?.theme)) {
        appConfig.gui.theme = "system";
      }
      if (!["cyan", "emerald", "cobalt", "purple", "amber"].includes(appConfig?.gui?.accent_color)) {
        appConfig.gui.accent_color = "cyan";
      }
      if (!["clear", "merge", "reencode"].includes(appConfig?.gui?.studio_paste_encoded_mode)) {
        appConfig.gui.studio_paste_encoded_mode = "clear";
      }
      studioEncodedViewMode = appConfig.gui.studio_paste_encoded_mode;
      await invokeTauri("save_app_settings", { config: appConfig });
      statusMessage = tr("status.config_saved");
    } catch (e) {
      statusMessage = `${tr("status.config_save_error")} ${e}`;
    }
  }

  // Gestión de URLs y Dominios Excluidos
  async function openIgnoredDomainsModal() {
    try {
      const domains = await invokeTauri("get_ignored_domains");
      ignoredDomainsList = Array.isArray(domains) ? [...domains] : [];
    } catch (e) {
      console.warn("Failed to load ignored domains:", e);
      if (appConfig?.ignore?.ignored_domains) {
        ignoredDomainsList = [...appConfig.ignore.ignored_domains];
      }
    }
    newIgnoredDomainInput = "";
    ignoredDomainSearch = "";
    showIgnoredDomainsModal = true;
  }

  function addIgnoredDomain() {
    const raw = newIgnoredDomainInput.trim();
    if (!raw) return;
    const parts = raw.split(/[\s,;]+/);
    let addedCount = 0;
    for (let p of parts) {
      let clean = p.trim().toLowerCase();
      clean = clean.replace(/^[a-z]+:\/\//i, '');
      clean = clean.split(/[\/?#:]/)[0];
      clean = clean.replace(/\.$/, '');
      if (clean && clean.includes('.') && !ignoredDomainsList.includes(clean)) {
        ignoredDomainsList = [...ignoredDomainsList, clean];
        addedCount++;
      }
    }
    newIgnoredDomainInput = "";
    if (addedCount > 0) {
      statusMessage = tr("status.domains_added");
    }
  }

  function removeIgnoredDomain(domain) {
    ignoredDomainsList = ignoredDomainsList.filter(d => d !== domain);
  }

  async function saveIgnoredDomains() {
    try {
      await invokeTauri("save_ignored_domains", { domains: ignoredDomainsList });
      if (appConfig && appConfig.ignore) {
        appConfig.ignore.ignored_domains = [...ignoredDomainsList];
      }
      showIgnoredDomainsModal = false;
      statusMessage = `${tr("status.domains_saved")} (${ignoredDomainsList.length}).`;
    } catch (e) {
      statusMessage = `${tr("status.domains_save_error")} ${e}`;
    }
  }

  function resetToDefaultIgnoredDomains() {
    ignoredDomainsList = [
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
    ];
    statusMessage = tr("status.domains_reset");
  }

  // Carga de Bóveda Inicial y Desbloqueo
  async function loadInitialVault() {
    try {
      const savedVault = localStorage.getItem("last_vault_path");
      let targetPath = savedVault;

      if (!targetPath) {
        const defaultInfo = await invokeTauri("get_default_vault_info", { password: null });
        if (defaultInfo && defaultInfo.path) {
          targetPath = defaultInfo.path;
        }
      }

      if (targetPath) {
        vaultPath = targetPath;
        pairsSelectedVault = targetPath;
        await checkAndLoadVault(targetPath, null);
      }
    } catch (err) {
      console.warn("Failed to load initial vault:", err);
    }
  }

  async function checkAndLoadVault(filePath, pwd = null) {
    unlockError = "";
    try {
      const meta = await invokeTauri("inspect_vault_file", { path: filePath, password: pwd });
      if (!meta.exists) {
        isVaultEncrypted = false;
        isVaultUnlocked = false;
        vaultMappings = [];
        initVaultTarget = filePath;
        showInitVaultModal = true;
        statusMessage = `${tr("status.vault_not_exist")} ${getPathBaseName(filePath)}`;
        return;
      }

      isVaultEncrypted = meta.is_encrypted;

      if (meta.is_encrypted && !meta.is_unlocked) {
        unlockTargetVault = filePath;
        isVaultUnlocked = false;
        showUnlockModal = true;
        statusMessage = `${tr("status.vault_encrypted_prompt")} ${filePath}`;
      } else {
        vaultMappings = meta.items || [];
        isVaultUnlocked = true;
        showUnlockModal = false;
        showInitVaultModal = false;
        unlockPassword = "";
        vaultPath = filePath;
        pairsSelectedVault = filePath;
        localStorage.setItem("last_vault_path", filePath);
        statusMessage = `${tr("status.vault_loaded")} ${filePath} (${vaultMappings.length} ${tr("status.mappings_unit")})`;
        refreshVaultsList();
      }
    } catch (err) {
      unlockError = String(err);
      statusMessage = "❌ " + err;
      setTimeout(() => {
        const el = document.getElementById("unlock-pwd-input");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
    }
  }

  async function handleInitVaultSubmit() {
    const pwd = initVaultPassword.trim();
    if (!pwd) {
      notifyAlert(tr("status.vault_pwd_mandatory_alert"));
      setTimeout(() => {
        const el = document.getElementById("init-vault-pwd");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
      return;
    }
    try {
      const targetName = initVaultTarget ? getPathBaseName(initVaultTarget) : "default.lexi";
      const created = await invokeTauri("create_vault_file", {
        name: targetName,
        password: pwd
      });
      showInitVaultModal = false;
      password = pwd;
      initVaultPassword = "";
      statusMessage = `${tr("status.vault_initialized")} ${targetName}`;
      await refreshVaultsList();
      await checkAndLoadVault(created, pwd);
    } catch (e) {
      notifyAlert(`${tr("status.vault_init_error")} ${e}`);
      setTimeout(() => {
        const el = document.getElementById("init-vault-pwd");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
    }
  }

  async function handleUnlockVaultSubmit() {
    if (!unlockPassword) {
      unlockError = tr("status.vault_enter_pwd_error");
      setTimeout(() => {
        const el = document.getElementById("unlock-pwd-input");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
      return;
    }
    password = unlockPassword;
    await checkAndLoadVault(unlockTargetVault || vaultPath, unlockPassword);
  }

  function handleCancelUnlock() {
    showUnlockModal = false;
    unlockPassword = "";
    unlockError = "";
  }

  async function openVaultFile() {
    try {
      const selected = await open({
        filters: [{ name: tr("dialogs.filter_vault"), extensions: ["lexi", "json"] }],
        multiple: false
      });
      if (selected) {
        vaultPath = selected;
        password = "";
        await checkAndLoadVault(selected, null);
      }
    } catch (err) {
      statusMessage = `${tr("status.vault_open_error")} ${err}`;
    }
  }

  function findPartialWordCandidates(clearText, protectedText, mappings) {
    if (!clearText || !protectedText || !mappings || mappings.length === 0) return [];
    const activeTokens = [];
    const vaultOriginals = new Set();
    for (const m of mappings) {
      if (!m || !m.original) continue;
      vaultOriginals.add(m.original);
      if (!m.omitted && m.pseudonym !== "=" && m.original.trim().length >= 3) {
        activeTokens.push({
          original: m.original,
          detectorType: getDetectorName(m.detector_type) || "Custom"
        });
      }
    }
    if (activeTokens.length === 0) return [];

    // Extraer palabras únicas del texto claro que sigan presentes sin codificar en el texto protegido
    const wordMatches = clearText.match(/[\p{L}\p{N}_-]{4,}/gu);
    if (!wordMatches) return [];
    const seenWords = new Set();
    const candidates = [];

    for (const word of wordMatches) {
      if (seenWords.has(word) || vaultOriginals.has(word)) continue;
      seenWords.add(word);
      if (!protectedText.includes(word)) continue;

      for (const tok of activeTokens) {
        if (word.length > tok.original.length && word.includes(tok.original)) {
          candidates.push({
            fullWord: word,
            matchedPart: tok.original,
            detectorType: tok.detectorType,
            selected: true
          });
          break;
        }
      }
      if (candidates.length >= 50) break;
    }
    return candidates;
  }

  async function confirmPartialMatchProtection() {
    const selected = partialMatchCandidates.filter(c => c.selected);
    if (selected.length === 0) {
      showPartialMatchModal = false;
      partialMatchCandidates = [];
      return;
    }
    applyingPartialMatches = true;
    try {
      let updated = vaultMappings;
      for (const item of selected) {
        let pseudo = autoGeneratePseudonym(item.fullWord, item.detectorType);
        if (!pseudo || hasDuplicatePseudonym(item.fullWord, pseudo)) {
          pseudo = `${item.detectorType.toUpperCase()}_${Math.random().toString(36).slice(2, 8).toUpperCase()}`;
        }
        updated = await invokeTauri("update_mapping_pair", {
          vaultPath: pairsSelectedVault || vaultPath,
          password: password || null,
          original: item.fullWord,
          pseudonym: pseudo,
          detectorType: item.detectorType
        });
      }
      vaultMappings = updated;
      showPartialMatchModal = false;
      partialMatchCandidates = [];
      await handleObfuscate();
    } catch (e) {
      notifyAlert(`${tr("status.pair_add_error")} ${e}`);
    } finally {
      applyingPartialMatches = false;
    }
  }

  function dismissPartialMatchModal() {
    showPartialMatchModal = false;
    partialMatchCandidates = [];
  }

  // Operaciones del Studio
  async function handleObfuscate() {
    if (!inputText.trim()) {
      statusMessage = tr("status.enter_clear_text_prompt");
      return;
    }
    loading = true;
    try {
      const activeEncMode = studioEncodedViewMode === "reencode" ? "reencode" : "expand_clear";
      const activeMerge = studioEncodedViewMode === "merge";
      const res = await invokeTauri("obfuscate_content", {
        text: inputText,
        formatStr: selectedFormat,
        vaultPath: vaultPath || null,
        password: password || null,
        encodedMode: activeEncMode,
        mergeChunks: activeMerge
      });
      outputText = res.obfuscated_text;
      lastReport = res.report;
      vaultMappings = res.mappings || [];
      studioDirection = "obfuscate";
      isEditingInput = false;
      isEditingOutput = false;
      statusMessage = `${tr("status.data_protected_ok")} ${res.report.replacements_applied} ${tr("status.tokens_protected_unit")} (${res.report.elapsed_ms.toFixed(2)}ms)`;
      if (autoCopyToClipboard && res.obfuscated_text) {
        try {
          await navigator.clipboard.writeText(res.obfuscated_text);
          copiedOutputFlash = true;
          setTimeout(() => {
            copiedOutputFlash = false;
          }, 2000);
          statusMessage = `${tr("status.data_protected_copied")} ${res.report.replacements_applied} (${res.report.elapsed_ms.toFixed(2)}ms)`;
        } catch (e) {
          console.warn("Auto-copy error:", e);
        }
      }
      pushToSessionHistory("obfuscate", res.report);
      const copiedMsg = autoCopyToClipboard && res.obfuscated_text ? tr("status.copied_Clipboard_suffix") : "";
      showStudioToast(`🛡️ ${res.report.replacements_applied} ${tr("status.tokens_protected_unit")}${copiedMsg}`, "success", !!copiedMsg);
      refreshVaultsList();
      const partialCandidates = findPartialWordCandidates(inputText, res.obfuscated_text, vaultMappings);
      if (partialCandidates.length > 0) {
        partialMatchCandidates = partialCandidates;
        showPartialMatchModal = true;
      }
    } catch (err) {
      statusMessage = `${tr("status.protect_error")} ${err}`;
    } finally {
      loading = false;
    }
  }

  async function handleDeobfuscate() {
    if (!outputText.trim()) {
      statusMessage = tr("status.enter_prot_text_prompt");
      return;
    }
    loading = true;
    try {
      const activeEncMode = studioEncodedViewMode === "reencode" ? "reencode" : "expand_clear";
      const activeMerge = studioEncodedViewMode === "merge";
      const res = await invokeTauri("deobfuscate_content", {
        text: outputText,
        formatStr: selectedFormat,
        vaultPath: vaultPath || null,
        password: password || null,
        customMappings: null,
        encodedMode: activeEncMode,
        mergeChunks: activeMerge
      });
      inputText = res.deobfuscated_text;
      lastReport = res.report;
      studioDirection = "deobfuscate";
      isEditingInput = false;
      isEditingOutput = false;
      deobfuscateSuccessFlash = true;
      setTimeout(() => {
        deobfuscateSuccessFlash = false;
      }, 2000);
      statusMessage = `${tr("status.data_restored_ok")} ${res.report.replacements_applied} ${tr("status.tokens_restored_unit")} (${res.report.elapsed_ms.toFixed(2)}ms)`;
      if (autoCopyToClipboard && res.deobfuscated_text) {
        try {
          await navigator.clipboard.writeText(res.deobfuscated_text);
          copiedInputFlash = true;
          setTimeout(() => {
            copiedInputFlash = false;
          }, 2000);
          statusMessage = `${tr("status.data_restored_copied")} ${res.report.replacements_applied} (${res.report.elapsed_ms.toFixed(2)}ms)`;
        } catch (e) {
          console.warn("Auto-copy error:", e);
        }
      }
      pushToSessionHistory("deobfuscate", res.report);
      const copiedMsg = autoCopyToClipboard && res.deobfuscated_text ? tr("status.copied_Clipboard_suffix") : "";
      showStudioToast(`🔄 ${res.report.replacements_applied} ${tr("status.tokens_restored_unit")}${copiedMsg}`, "success", !!copiedMsg);
    } catch (err) {
      statusMessage = `${tr("status.restore_error")} ${err}`;
    } finally {
      loading = false;
    }
  }

  async function processFilePathInStudio(selected, reverse = false, customOptions = null) {
    if (!selected) return;
    try {
      loading = true;
      const useCopy = customOptions ? customOptions.copyMode : copyMode;
      const activeSuffix = customOptions?.suffix || (reverse ? ".restaurado" : copySuffix);
      const useMd = customOptions ? (hasPandoc && customOptions.exportMarkdown) : (hasPandoc && exportMarkdown);
      const protectName = customOptions ? !!customOptions.protectFilename : false;
      const fileEncMode = customOptions?.encodedMode || "reencode";
      const fileMergeChunks = !!customOptions?.mergeChunks;
      const savePlainCopy = !!customOptions?.savePlainCopy;
      const plainSuffix = customOptions?.plainSuffix || ".plain";

      let outPath = selected;
      if (useCopy) {
        const dotIdx = selected.lastIndexOf(".");
        if (dotIdx !== -1) {
          outPath = selected.substring(0, dotIdx) + activeSuffix + selected.substring(dotIdx);
        } else {
          outPath = selected + activeSuffix;
        }
      }

      let rep;
      try {
        rep = await invokeTauri("process_file_command", {
          inputPath: selected,
          outputPath: outPath,
          formatStr: selectedFormat,
          vaultPath: vaultPath || null,
          password: password || null,
          reverse: reverse,
          exportMd: useMd,
          forceResources: false,
          protectFilename: protectName,
          encodedMode: fileEncMode,
          mergeChunks: fileMergeChunks
        });
      } catch (e) {
        const errStr = String(e);
        if (errStr.startsWith("RESOURCE_WARNING:")) {
          const msg = errStr.replace("RESOURCE_WARNING:", "");
          if (await askConfirm(`${tr("status.resource_warning_confirm")}\n\n${msg}`)) {
            rep = await invokeTauri("process_file_command", {
              inputPath: selected,
              outputPath: outPath,
              formatStr: selectedFormat,
              vaultPath: vaultPath || null,
              password: password || null,
              reverse: reverse,
              exportMd: useMd,
              forceResources: true,
              protectFilename: protectName,
              encodedMode: fileEncMode,
              mergeChunks: fileMergeChunks
            });
          } else {
            statusMessage = tr("status.op_cancelled_resources");
            return;
          }
        } else {
          throw e;
        }
      }
      let plainOutPath = null;
      let plainRep = null;
      if (savePlainCopy) {
        const dotIdx = selected.lastIndexOf(".");
        if (dotIdx !== -1) {
          plainOutPath = selected.substring(0, dotIdx) + plainSuffix + selected.substring(dotIdx);
        } else {
          plainOutPath = selected + plainSuffix + ".txt";
        }
        plainRep = await invokeTauri("save_plain_decoded_file", {
          inputPath: selected,
          outputPath: plainOutPath,
          formatStr: selectedFormat,
          mergeChunks: fileMergeChunks
        });
      }

      lastReport = rep;
      statusMessage = `✅ ${reverse ? tr("status.file_restored_title") : tr("status.file_protected_title")} (${rep.replacements_applied}). -> ${outPath}`;
      actionResultModal = {
        title: reverse ? tr("status.file_restored_title") : tr("status.file_protected_title"),
        type: "success",
        message: reverse
          ? tr("status.file_restored_msg")
          : tr("status.file_protected_msg"),
        details: [
          { label: tr("status.label_source_file"), value: selected.split(/[/\\]/).pop() },
          { label: tr("status.label_saved_file"), value: outPath.split(/[/\\]/).pop() },
          ...(plainOutPath ? [{ label: tr("status.label_saved_plain_file"), value: `${plainOutPath.split(/[/\\]/).pop()} (${plainRep?.blocks_decoded || 0})` }] : []),
          { label: reverse ? tr("status.tokens_restored_unit") : tr("status.tokens_protected_unit"), value: `${rep.replacements_applied}` },
          ...(rep.encoded_blocks_processed > 0 ? [{ label: tr("status.label_encoded_blocks"), value: `${rep.encoded_blocks_processed}` }] : []),
          { label: tr("status.label_time"), value: `${rep.elapsed_ms.toFixed(2)} ms` },
          { label: tr("status.label_exported_md"), value: useMd ? `${tr("common.yes")} (.md)` : tr("common.no") }
        ],
        canViewPairs: true
      };
      refreshVaultsList();
    } catch (err) {
      statusMessage = `${tr("status.file_process_error")} ${err}`;
    } finally {
      loading = false;
    }
  }

  async function openFileToProcess(reverse = false) {
    try {
      const selected = await open({
        filters: [
          { name: "Documents & Logs", extensions: ["txt", "log", "json", "xml", "csv", "tsv", "docx", "xlsx", "pptx", "md", "markdown"] },
          { name: "All files", extensions: ["*"] }
        ],
        multiple: false
      });
      if (selected) {
        await processFilePathInStudio(selected, reverse);
      }
    } catch (err) {
      statusMessage = `${tr("status.file_open_error")} ${err}`;
    }
  }

  // Operaciones del Escáner y Drag & Drop
  async function auditFilePath(filePath) {
    if (!filePath) return;
    try {
      loading = true;
      detectedItems = [];
      auditSummary = null;
      activeTab = "studio";
      studioSubView = "audit";
      const res = await invokeTauri("scan_file_command", {
        path: filePath,
        vaultPath: pairsSelectedVault || vaultPath || null,
        password: password || null
      });
      detectedItems = res.items || [];
      auditSummary = res;
      statusMessage = `🔍 ${tr("status.file_scan_done_title")}: ${res.total_entities}`;
      actionResultModal = {
        title: tr("status.file_scan_done_title"),
        type: "info",
        message: tr("status.file_scan_done_msg"),
        details: [
          { label: tr("status.label_inspected_file"), value: getPathBaseName(filePath) },
          { label: tr("status.label_conf_tokens"), value: `${res.total_entities}` },
          { label: tr("status.label_omitted_fp"), value: `${(res.items || []).filter(i => i.omitted).length}` }
        ]
      };
    } catch (err) {
      statusMessage = `${tr("status.file_scan_error")} ${err}`;
    } finally {
      loading = false;
    }
  }

  async function openFileToAudit() {
    try {
      const selected = await open({
        filters: [{ name: "Text & Log files", extensions: ["*"] }],
        multiple: false
      });
      if (selected) {
        await auditFilePath(selected);
      }
    } catch (err) {
      statusMessage = `${tr("status.file_open_error")} ${err}`;
    }
  }

  async function auditDirectoryPath(dirPath) {
    if (!dirPath) return;
    try {
      loading = true;
      isScanningDirectory = true;
      detectedItems = [];
      auditSummary = null;
      activeTab = "studio";
      studioSubView = "audit";
      scanCurrentFile = tr("status.dir_scan_starting");
      scanFilesCount = 0;
      scanFilesIgnored = 0;
      scanEntitiesCount = 0;
      statusMessage = `${tr("status.dir_scanning")} ${dirPath}`;

      const res = await invokeTauri("scan_directory_command", {
        dirPath,
        recursive: recursiveScan,
        noGitIgnore: noGitIgnoreScan,
        vaultPath: pairsSelectedVault || vaultPath || null,
        password: password || null
      });
      auditSummary = res;
      statusMessage = `🔍 ${tr("status.dir_scan_done_title")}: ${res.files_scanned} (${res.total_entities})`;
      actionResultModal = {
        title: tr("status.dir_scan_done_title"),
        type: "info",
        message: tr("status.dir_scan_done_msg"),
        details: [
          { label: tr("status.label_directory"), value: getPathBaseName(dirPath) },
          { label: tr("audit.files_analyzed"), value: `${res.files_scanned}` },
          { label: tr("audit.files_omitted"), value: `${res.files_ignored}` },
          { label: tr("status.label_conf_tokens"), value: `${res.total_entities}` }
        ]
      };
    } catch (err) {
      statusMessage = `${tr("status.dir_scan_error")} ${err}`;
    } finally {
      loading = false;
      isScanningDirectory = false;
    }
  }

  async function openDirectoryToAudit() {
    try {
      const selected = await open({
        directory: true,
        multiple: false
      });
      if (selected) {
        await auditDirectoryPath(selected);
      }
    } catch (err) {
      statusMessage = `${tr("status.dir_open_error")} ${err}`;
    }
  }

  async function handleClearTextPaste() {
    studioDirection = "obfuscate";
    isPastingInput = true;
    await tick();
    setTimeout(async () => {
      isPastingInput = false;
      if (showTokenBadges) {
        isEditingInput = false;
      }
      const rawPasted = inputText;
      const textToScanRaw = rawPasted.trim();
      if (!textToScanRaw) return;
      try {
        loading = true;
        detectedItems = [];
        auditSummary = null;

        // Inspeccionar si el texto pegado contiene bloques codificados legibles (Base64 / Hex / URL)
        let effectiveScanText = textToScanRaw;
        try {
          const encInfo = await invokeTauri("inspect_and_decode_encoded", { text: rawPasted });
          if (encInfo && encInfo.blocks_decoded > 0) {
            rawEncodedPasteBuffer = rawPasted;
            encodedPasteResult = encInfo;
            const preferred = appConfig?.gui?.studio_paste_encoded_mode || "clear";
            const chosenMode = (preferred === "merge" && !encInfo.merged_chunks_text) ? "clear" : preferred;
            studioEncodedViewMode = chosenMode;
            if (chosenMode === "merge" && encInfo.merged_chunks_text) {
              inputText = encInfo.merged_chunks_text;
              effectiveScanText = inputText;
            } else if (chosenMode === "clear") {
              inputText = encInfo.expanded_text;
              effectiveScanText = inputText;
            }
          } else {
            rawEncodedPasteBuffer = "";
            encodedPasteResult = null;
          }
        } catch (decErr) {
          console.warn("Encoded content inspection warning:", decErr);
        }

        const res = await invokeTauri("scan_content", {
          content: effectiveScanText,
          vaultPath: pairsSelectedVault || vaultPath || null,
          password: password || null
        });

        detectedItems = (res.items || []).map(item => ({
          ...item,
          file: `[${tr("tabs.studio")}]`
        }));

        auditSummary = {
          files_scanned: 1,
          files_ignored: 0,
          total_entities: res.total_entities,
          vault_used: pairsSelectedVault || "Session"
        };

        if (res.total_entities > 0) {
          isEditingInput = false;
          studioSubView = "audit";
          showTextScanPanel = false;
          statusMessage = `${tr("status.text_analyzed_new")} (${res.total_entities})`;
        } else {
          isEditingInput = false;
          statusMessage = tr("status.text_analyzed_all_known");
        }
      } catch (err) {
        statusMessage = `${tr("status.text_audit_error")} ${err}`;
      } finally {
        loading = false;
      }
    }, 0);
  }

  async function handleProtectedTextPaste() {
    studioDirection = "deobfuscate";
    isPastingOutput = true;
    await tick();
    setTimeout(() => {
      isPastingOutput = false;
      if (showTokenBadges) {
        isEditingOutput = false;
      }
    }, 0);
  }

  async function scanCurrentStudioText() {
    const textToScan = inputText.trim() || outputText.trim() || textToAudit.trim();
    if (!textToScan) {
      statusMessage = tr("status.enter_audit_text_prompt");
      return;
    }
    try {
      loading = true;
      detectedItems = [];
      auditSummary = null;
      studioSubView = "audit";

      const res = await invokeTauri("scan_content", {
        content: textToScan,
        vaultPath: pairsSelectedVault || vaultPath || null,
        password: password || null
      });

      detectedItems = (res.items || []).map(item => ({
        ...item,
        file: `[${tr("tabs.studio")}]`
      }));

      auditSummary = {
        files_scanned: 1,
        files_ignored: 0,
        total_entities: res.total_entities,
        vault_used: pairsSelectedVault || "Session"
      };

      if (res.total_entities === 0) {
        statusMessage = tr("status.text_analyzed_none");
      } else {
        showTextScanPanel = false;
        statusMessage = `${tr("status.text_analyzed_new")} (${res.total_entities})`;
      }
    } catch (err) {
      statusMessage = `${tr("status.text_audit_error")} ${err}`;
      actionResultModal = {
        title: tr("status.text_audit_error"),
        type: "info",
        message: `${tr("status.text_audit_error")} ${err}`,
        details: []
      };
    } finally {
      loading = false;
    }
  }

  async function scanPastedText() {
    if (!textToAudit.trim()) return;
    try {
      loading = true;
      detectedItems = [];
      auditSummary = null;
      activeTab = "studio";
      studioSubView = "audit";

      const res = await invokeTauri("scan_content", {
        content: textToAudit,
        vaultPath: pairsSelectedVault || vaultPath || null,
        password: password || null
      });

      detectedItems = (res.items || []).map(item => ({
        ...item,
        file: `[${tr("tabs.watch")}]`
      }));

      auditSummary = {
        files_scanned: 1,
        files_ignored: 0,
        total_entities: res.total_entities,
        vault_used: pairsSelectedVault || "Session"
      };

      if (res.total_entities === 0) {
        statusMessage = tr("status.text_analyzed_none");
        showTextScanPanel = true;
      } else {
        statusMessage = `${tr("status.text_analyzed_new")} (${res.total_entities})`;
        showTextScanPanel = false;
      }
    } catch (err) {
      statusMessage = `${tr("status.text_audit_error")} ${err}`;
      actionResultModal = {
        title: tr("status.text_audit_error"),
        type: "info",
        message: `${tr("status.text_audit_error")} ${err}`,
        details: []
      };
    } finally {
      loading = false;
    }
  }

  function clearScanResults() {
    detectedItems = [];
    auditSummary = null;
    selectedScanOriginals = [];
    textToAudit = "";
    isEditingInput = false;
    isEditingOutput = false;
    studioSubView = "transform";
    statusMessage = tr("status.audit_reset");
  }

  function sendPastedTextToStudio() {
    if (!textToAudit.trim()) return;
    inputText = textToAudit;
    textToAudit = "";
    detectedItems = [];
    auditSummary = null;
    selectedScanOriginals = [];
    activeTab = "studio";
    studioSubView = "transform";
    statusMessage = tr("status.text_transferred");
  }

  async function handleDroppedPath(droppedPath, targetPanel = "deobfuscated") {
    if (!droppedPath) return;
    try {
      const isDir = await invokeTauri("is_directory", { path: droppedPath });
      const itemName = droppedPath.split(/[/\\]/).filter(Boolean).pop() || droppedPath;
      const isReverse = (targetPanel === "obfuscated");
      const defaultSuffix = isReverse ? ".restaurado" : copySuffix;
      
      studioDropModal = {
        path: droppedPath,
        name: itemName,
        isDir: isDir,
        isReverse: isReverse,
        copyMode: true,
        suffix: defaultSuffix,
        saveSuffixDefault: false,
        cleanCache: true,
        exportMarkdown: hasPandoc && exportMarkdown,
        protectFilename: false,
        encodedMode: "reencode",
        mergeChunks: false,
        savePlainCopy: false,
        plainSuffix: ".plain"
      };
      activeTab = "studio";
      studioSubView = "transform";
      statusMessage = `${tr("status.item_ready_to_process")} ${itemName}`;
    } catch (err) {
      statusMessage = `${tr("status.dropped_item_error")} ${err}`;
    }
  }

  function computeOutputPreview(modal) {
    if (!modal) return "";
    if (modal.isDir) {
      if (!modal.copyMode) return `${modal.name} (${tr("modals.preview_dir_in_place")})`;
      return `${modal.name}${modal.suffix || ''}/ (${tr("modals.preview_dir_copies")})`;
    }
    if (!modal.copyMode) return `${modal.name} (${tr("modals.preview_file_overwrite")})`;
    const sfx = modal.suffix || "";
    const dotIdx = modal.name.lastIndexOf(".");
    const baseStem = dotIdx !== -1 ? modal.name.substring(0, dotIdx) : modal.name;
    const ext = dotIdx !== -1 ? modal.name.substring(dotIdx) : "";
    
    if (modal.protectFilename && !modal.isReverse) {
      return `Protected_${baseStem}${sfx}${ext}`;
    }
    return `${baseStem}${sfx}${ext}`;
  }

  function computePlainOutputPreview(modal) {
    if (!modal || modal.isDir) return "";
    const sfx = modal.plainSuffix || ".plain";
    const dotIdx = modal.name.lastIndexOf(".");
    const baseStem = dotIdx !== -1 ? modal.name.substring(0, dotIdx) : modal.name;
    const ext = dotIdx !== -1 ? modal.name.substring(dotIdx) : ".txt";
    return `${baseStem}${sfx}${ext}`;
  }

  async function savePlainDecodedFromStudio() {
    if (!inputText) return;
    try {
      const destPath = await save({
        defaultPath: "decoded_plain.txt",
        filters: [{ name: "Plain Text", extensions: ["txt", "log", "json", "xml", "csv"] }]
      });
      if (!destPath) return;
      const activeMerge = studioEncodedViewMode === "merge";
      const rep = await invokeTauri("save_plain_decoded_text", {
        text: rawEncodedPasteBuffer || inputText,
        outputPath: destPath,
        formatStr: selectedFormat,
        mergeChunks: activeMerge
      });
      statusMessage = `✅ ${tr("status.plain_exported_ok")} -> ${rep.output_path} (${rep.blocks_decoded})`;
    } catch (err) {
      statusMessage = `${tr("status.file_process_error")} ${err}`;
    }
  }

  async function confirmStudioDropModal() {
    if (!studioDropModal) return;
    const { path, isDir, isReverse, copyMode, suffix, saveSuffixDefault, cleanCache, exportMarkdown: expMd, protectFilename: protName, encodedMode: encMode, mergeChunks: mrgChunks, savePlainCopy, plainSuffix } = studioDropModal;
    studioDropModal = null;

    try {
      if (saveSuffixDefault && suffix) {
        copySuffix = suffix;
        if (appConfig?.gui) {
          appConfig.gui.output_suffix = suffix;
          await saveSettings();
        }
      }

      if (isDir) {
        if (cleanCache) {
          await invokeTauri("clear_scan_cache_command");
          statusMessage = tr("status.session_cache_cleared");
        }
        activeTab = "studio";
        studioSubView = "audit";
        await auditDirectoryPath(path);
        statusMessage = `📁 ${tr("status.item_ready_to_process")} ${path}`;
      } else {
        await processFilePathInStudio(path, isReverse, {
          copyMode,
          suffix,
          exportMarkdown: expMd,
          protectFilename: protName,
          encodedMode: encMode === "merge" ? "expand_clear" : encMode,
          mergeChunks: encMode === "merge" || !!mrgChunks,
          savePlainCopy: !!savePlainCopy,
          plainSuffix: plainSuffix || ".plain"
        });
      }
    } catch (err) {
      statusMessage = `${tr("status.dropped_item_error")} ${err}`;
    }
  }

  function cancelStudioDropModal() {
    studioDropModal = null;
  }

  async function cancelScan() {
    try {
      await invokeTauri("cancel_scan_command");
      statusMessage = tr("status.cancelling_scan");
    } catch (err) {
      console.warn("Failed to cancel scan:", err);
    }
  }

  // Selección y Omisión en la Pestaña Escáner
  let selectedScanOriginals = [];

  function toggleSelectAllScanItems() {
    if (selectedScanOriginals.length === detectedItems.length) {
      selectedScanOriginals = [];
    } else {
      selectedScanOriginals = detectedItems.map(it => it.original);
    }
  }

  function handleBatchOmitScanItems(shouldOmit) {
    if (selectedScanOriginals.length === 0) {
      detectedItems = detectedItems.map(it => {
        return {
          ...it,
          omitted: shouldOmit,
          pseudonym: shouldOmit ? "=" : (it.pseudonym === "=" ? `[TOKEN_${Math.floor(0x1000 + Math.random() * 0xEFFF).toString(16).toUpperCase()}]` : it.pseudonym)
        };
      });
      statusMessage = shouldOmit
        ? tr("status.all_marked_omit")
        : tr("status.all_reactivated_protect");
    } else {
      detectedItems = detectedItems.map(it => {
        if (selectedScanOriginals.includes(it.original)) {
          return {
            ...it,
            omitted: shouldOmit,
            pseudonym: shouldOmit ? "=" : (it.pseudonym === "=" ? `[TOKEN_${Math.floor(0x1000 + Math.random() * 0xEFFF).toString(16).toUpperCase()}]` : it.pseudonym)
          };
        }
        return it;
      });
      statusMessage = shouldOmit
        ? tr("status.all_marked_omit")
        : tr("status.all_reactivated_protect");
      selectedScanOriginals = [];
    }
  }

  function toggleSingleScanOmit(item) {
    item.omitted = !item.omitted;
    if (item.omitted) {
      item.pseudonym = "=";
    } else if (item.pseudonym === "=") {
      item.pseudonym = `[TOKEN_${Math.floor(0x1000 + Math.random() * 0xEFFF).toString(16).toUpperCase()}]`;
    }
    detectedItems = [...detectedItems];
  }

  async function handleSaveScanToVault() {
    if (detectedItems.length === 0) return;
    const targetVault = pairsSelectedVault || vaultPath || 'default.lexi';
    try {
      const itemsToSave = detectedItems.map(it => ({
        original: it.original,
        pseudonym: it.omitted ? "=" : it.pseudonym,
        detector_type: it.detector_type,
        omitted: !!it.omitted
      }));

      let existingItems = [];
      try {
        const meta = await invokeTauri("inspect_vault_file", { path: targetVault, password: password || null });
        if (meta && meta.items) {
          existingItems = meta.items;
        }
      } catch (_) {}

      const combinedMap = new Map();
      for (const it of existingItems) {
        combinedMap.set(it.original, it);
      }
      for (const it of itemsToSave) {
        combinedMap.set(it.original, it);
      }

      const mergedList = Array.from(combinedMap.values());
      await invokeTauri("save_vault_file", {
        path: targetVault,
        password: password || null,
        items: mergedList
      });

      vaultMappings = mergedList;
      statusMessage = `${tr("status.entities_saved_vault")} ${itemsToSave.length} -> ${getPathBaseName(targetVault)}`;
      
      // Limpiar de la pantalla los elementos guardados y regresar a Transformación
      const savedOriginals = new Set(itemsToSave.map(it => it.original));
      detectedItems = detectedItems.filter(it => !savedOriginals.has(it.original));
      selectedScanOriginals = []; // Limpiar selección
      isEditingInput = false;
      isEditingOutput = false;
      studioSubView = "transform";

      await refreshVaultsList();
    } catch (e) {
      notifyAlert(`${tr("status.vault_save_mappings_error")} ${e}`);
    }
  }

  // Operaciones de la Pestaña Pares
  async function loadPairsForVault(path) {
    if (!path) return;
    try {
      pairsSelectedVault = path;
      const meta = await invokeTauri("inspect_vault_file", { path, password: password || null });
      if (meta.is_encrypted && !meta.is_unlocked) {
        unlockTargetVault = path;
        showUnlockModal = true;
      } else {
        vaultMappings = meta.items || [];
      }
    } catch (e) {
      statusMessage = `${tr("status.vault_load_pairs_error")} ${e}`;
    }
  }

  // Diccionarios Sintéticos Fijos en Inglés (Independientes del idioma activo)
  const EN_FIRST_NAMES = [
    "James", "Emma", "Oliver", "Sophia", "Liam", "Charlotte", "Ethan", "Amelia",
    "Mason", "Harper", "Lucas", "Evelyn", "Logan", "Abigail", "Alex", "Jordan",
    "Benjamin", "Mia", "Henry", "Ella", "Sebastian", "Grace", "Jack", "Chloe",
    "Owen", "Victoria", "Daniel", "Riley", "Matthew", "Nora", "Samuel", "Hannah"
  ];

  const EN_LAST_NAMES = [
    "Smith", "Johnson", "Carter", "Miller", "Davis", "Anderson", "Taylor", "Thomas",
    "Moore", "Martin", "Thompson", "White", "Clark", "Walker", "Hall", "Turner",
    "Wright", "Harris", "Hill", "Scott", "Green", "Adams", "Baker", "Nelson",
    "Mitchell", "Roberts", "Phillips", "Campbell", "Parker", "Evans", "Edwards", "Collins"
  ];

  const EN_STREET_NAMES = [
    "Oak", "Maple", "Baker", "Evergreen", "Pine", "Cedar", "Elm", "Sunset",
    "Highland", "Willow", "Meadow", "River", "Park", "Chestnut", "Walnut", "Birch",
    "Hawthorne", "Magnolia", "Sycamore", "Orchard", "Summit", "Valley", "Harbor", "Ridge"
  ];

  const EN_STREET_SUFFIXES = [
    "Street", "Avenue", "Drive", "Road", "Lane", "Boulevard", "Way", "Court"
  ];

  const EN_USER_HANDLES = [
    "jdoe", "areed", "mcarter", "sconnor", "tanderson", "oclark", "emiller", "lwalker",
    "jsmith", "bwright", "hscott", "gadams", "dbaker", "cnelson", "kmitchell", "proberts",
    "mphillips", "ecampbell", "rparker", "jevans", "tedwards", "acollins", "nharris", "sturner",
    "lhall", "ewhite", "cmartin", "amoore", "pthomas", "jtaylor", "mdavis", "ojohnson"
  ];

  const EN_NETBIOS_DOMAINS = [
    "CONTOSO", "FABRIKAM", "NORTHWIND", "LITWARE", "TAILSPIN", "WOODGROVE", "ALPINE", "ADVENTURE"
  ];

  const EN_MIDDLE_INITIALS = "ABCDEFGHJKLMNPQRSTUVWXYZ";

  const STREET_KEYWORDS_SET = new Set([
    "calle", "c/", "avda", "avda.", "av.", "avenida", "paseo", "plaza", "pza",
    "camino", "carretera", "ctra", "ronda", "travesia", "travesía", "glorieta",
    "street", "st", "st.", "avenue", "ave", "ave.", "road", "rd", "boulevard",
    "blvd", "lane", "ln", "drive", "dr", "way", "court", "ct"
  ]);

  const INTERNAL_UPN_SUFFIXES = [
    ".local", ".corp", ".internal", ".lan", ".intranet", ".priv", ".ad", ".home"
  ];

  function getFriendlyDetectorLabel(dt) {
    const clean = getDetectorName(dt);
    const map = {
      IPv4: tr("detectors.ipv4"),
      IPv6: tr("detectors.ipv6"),
      Username: tr("detectors.username"),
      PersonName: tr("detectors.person_name"),
      Address: tr("detectors.address"),
      Telephone: tr("detectors.telephone"),
      Email: tr("detectors.email"),
      SpanishDniNie: tr("detectors.dni"),
      "DNI/NIE": tr("detectors.dni"),
      DomainFqdn: tr("detectors.domain"),
      "Domain/FQDN": tr("detectors.domain"),
      CreditCard: tr("detectors.credit_card"),
      "Credit Card": tr("detectors.credit_card"),
      GuidUuid: tr("detectors.guid"),
      "GUID/UUID": tr("detectors.guid"),
      GenericToken: tr("detectors.generic"),
      "Generic Token": tr("detectors.generic"),
    };
    return map[clean] || clean;
  }

  function buildClientStructuralSkeleton(raw) {
    const trimmed = (raw || "").trim();
    if (!trimmed) return { sampleSkeleton: "", skeletonCompact: "", wordCount: 0, hints: [] };
    const wordCount = trimmed.split(/\s+/).filter(Boolean).length;

    let sampleSkeleton = "";
    for (const ch of Array.from(trimmed).slice(0, 120)) {
      if (ch >= "A" && ch <= "Z") sampleSkeleton += "A";
      else if (ch >= "a" && ch <= "z") sampleSkeleton += "a";
      else if (ch >= "0" && ch <= "9") sampleSkeleton += "9";
      else if (/\p{Lu}/u.test(ch)) sampleSkeleton += "Á";
      else if (/\p{L}/u.test(ch)) sampleSkeleton += "á";
      else if ("\\@.-_/:+,$()[]".includes(ch)) sampleSkeleton += ch;
      else if (/\s/.test(ch)) sampleSkeleton += " ";
      else sampleSkeleton += "#";
    }

    let skeletonCompact = "";
    for (let i = 0; i < sampleSkeleton.length; ) {
      const ch = sampleSkeleton[i];
      if ("AaÁá9 ".includes(ch)) {
        let count = 1;
        while (i + count < sampleSkeleton.length && sampleSkeleton[i + count] === ch) count++;
        if (ch === " ") skeletonCompact += " ";
        else skeletonCompact += count >= 2 ? `${ch}+` : ch;
        i += count;
      } else {
        skeletonCompact += ch;
        i += 1;
      }
    }

    const hints = [];
    const lower = trimmed.toLowerCase();
    const bsIdx = trimmed.indexOf("\\");
    if (bsIdx > 0 && bsIdx < trimmed.length - 1 && trimmed.indexOf("\\", bsIdx + 1) === -1) {
      hints.push("backslash_domain_user");
      if (trimmed.endsWith("$")) hints.push("machine_account_dollar");
    }
    const atIdx = lower.indexOf("@");
    if (atIdx > 0 && atIdx < lower.length - 1) {
      const dom = lower.slice(atIdx + 1);
      if (INTERNAL_UPN_SUFFIXES.some(sfx => dom.endsWith(sfx))) hints.push("upn_internal_domain");
      else if (dom.includes(".")) hints.push("email_at");
    }
    const wordsLower = lower.split(/\s+/).filter(Boolean);
    if (wordsLower.length > 0 && (STREET_KEYWORDS_SET.has(wordsLower[0]) || lower.startsWith("c/") || wordsLower.some(w => STREET_KEYWORDS_SET.has(w)))) {
      hints.push("street_prefix");
    }
    if (/^\+\d/.test(trimmed)) hints.push("plus_country_code");
    if (/^(?:svc|adm|admin)[_-]/i.test(trimmed)) hints.push("service_prefix");
    const lettersOnly = Array.from(trimmed).filter(c => /\p{L}/u.test(c));
    if (lettersOnly.length > 0 && lettersOnly.every(c => /\p{Lu}/u.test(c))) hints.push("all_caps");
    if (wordCount >= 2) hints.push("multi_word");

    return { sampleSkeleton, skeletonCompact, wordCount, hints };
  }

  function lookupLearnedDetectorType(raw) {
    const rules = detectorLearningStore?.rules;
    if (!rules || rules.length === 0) return null;
    const { sampleSkeleton, skeletonCompact, hints } = buildClientStructuralSkeleton(raw);
    if (!skeletonCompact) return null;
    const hintsKey = hints.join("|");

    for (const r of rules) {
      if (r.sample_skeleton === sampleSkeleton && (r.hints || []).join("|") === hintsKey) {
        return r.user_confirmed;
      }
    }
    for (const r of rules) {
      if (r.skeleton_compact === skeletonCompact && (r.hints || []).join("|") === hintsKey) {
        return r.user_confirmed;
      }
    }
    return null;
  }

  function inferPairDetectorInfo(val, category, manualOverride = "") {
    const trimmed = (val || "").trim();
    const cleanIpCandidate = trimmed.replace(/\\\./g, ".");

    const isIpv6Val = (s) => s.includes(":") && /^(?:[0-9a-fA-F]{0,4}:){2,7}[0-9a-fA-F]{0,4}$/.test(s);
    const isIpv4Val = (s) => {
      if (!/^(?:\d{1,3}\.){3}\d{1,3}$/.test(s)) return false;
      return s.split(".").every(o => Number(o) >= 0 && Number(o) <= 255);
    };

    let autoPredicted = "GenericToken";
    let fromLearning = false;

    if (!trimmed) {
      if (category === "Identity") autoPredicted = "PersonName";
      else if (category === "Network") autoPredicted = "IPv4";
      else autoPredicted = "GenericToken";
    } else if (category === "GenericToken") {
      autoPredicted = "GenericToken";
    } else {
      if (category === "Auto") {
        const learned = lookupLearnedDetectorType(trimmed);
        if (learned) {
          autoPredicted = learned;
          fromLearning = true;
        }
      }

      if (!fromLearning) {
        const words = trimmed.split(/\s+/).filter(Boolean);
        const lower = trimmed.toLowerCase();
        const digitsCount = (trimmed.match(/\d/g) || []).length;

        if (isIpv4Val(cleanIpCandidate)) {
          autoPredicted = "IPv4";
        } else if (isIpv6Val(trimmed)) {
          autoPredicted = "IPv6";
        } else if (/^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/.test(trimmed)) {
          autoPredicted = "GuidUuid";
        } else if (/^[A-Za-z0-9._-]+\\[A-Za-z0-9._$-]+$/.test(trimmed)) {
          autoPredicted = "Username";
        } else if (/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(trimmed)) {
          const dom = lower.split("@")[1] || "";
          if (category === "Identity" || INTERNAL_UPN_SUFFIXES.some(sfx => dom.endsWith(sfx))) {
            autoPredicted = "Username";
          } else {
            autoPredicted = "Email";
          }
        } else if (/^(?:\d{8}[A-Za-z]|[XYZxyz]\d{7}[A-Za-z])$/.test(trimmed)) {
          autoPredicted = "SpanishDniNie";
        } else if (digitsCount >= 13 && digitsCount <= 19 && /^(?:\d[ -]*?){13,19}$/.test(trimmed)) {
          autoPredicted = "CreditCard";
        } else if (digitsCount >= 7 && digitsCount <= 15 && /^\+?\d[\d\s().-]{5,18}\d$/.test(trimmed)) {
          autoPredicted = "Telephone";
        } else if (
          lower.startsWith("c/") ||
          words.some(w => STREET_KEYWORDS_SET.has(w.toLowerCase().replace(/[,.:;]$/, ""))) ||
          (words.length >= 2 && /\p{L}{2,}/u.test(trimmed) && /\b\d{1,4}[A-Za-zºª]?\b/.test(trimmed) && /[,\s]/.test(trimmed))
        ) {
          autoPredicted = "Address";
        } else if (
          category !== "Identity" &&
          words.length === 1 &&
          /^(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+(?:com|org|net|edu|gov|io|es|eu|co|uk|de|fr|it|pt|local|internal|corp|lan|intranet)$/i.test(trimmed)
        ) {
          autoPredicted = "DomainFqdn";
        } else if (category === "Network") {
          autoPredicted = trimmed.includes(":") ? "IPv6" : (trimmed.includes(".") ? "DomainFqdn" : "IPv4");
        } else if (words.length === 1) {
          if (/^[\p{L}][\p{L}'-]{1,30}$/u.test(trimmed) && /^\p{Lu}/u.test(trimmed)) {
            autoPredicted = "PersonName";
          } else if (/^[a-zA-Z0-9._$-]{3,36}$/.test(trimmed)) {
            autoPredicted = "Username";
          } else {
            autoPredicted = category === "Identity" ? "PersonName" : "GenericToken";
          }
        } else if (words.length >= 2 && words.every(w => /^[\p{L}.'-]+$/u.test(w))) {
          autoPredicted = "PersonName";
        } else {
          autoPredicted = category === "Identity" ? "PersonName" : "GenericToken";
        }
      }
    }

    let resolvedType = autoPredicted;
    if (manualOverride) {
      if (manualOverride === "IP") {
        resolvedType = isIpv6Val(trimmed) ? "IPv6" : "IPv4";
      } else {
        resolvedType = manualOverride;
      }
    }

    return { resolvedType, autoPredicted, fromLearning };
  }

  $: currentAddPairDetection = inferPairDetectorInfo(newPairOriginal, newPairType, newPairManualOverride);

  function getUsedPseudonymsLowerSet() {
    const used = new Set();
    for (const m of (vaultMappings || [])) {
      if (m && m.pseudonym && m.pseudonym !== "=") {
        used.add(String(m.pseudonym).toLowerCase());
      }
    }
    return used;
  }

  function pickUniqueFromListOrEscalate(baseCandidates, tier2Generator, tier3Prefix, usedSet) {
    const freeBase = baseCandidates.filter(c => !usedSet.has(c.toLowerCase()));
    if (freeBase.length > 0) {
      return freeBase[Math.floor(Math.random() * freeBase.length)];
    }
    for (let i = 0; i < 64; i++) {
      const candidate = tier2Generator(i);
      if (candidate && !usedSet.has(candidate.toLowerCase())) {
        return candidate;
      }
    }
    let seq = 2;
    while (seq < 100000) {
      const fallback = `${tier3Prefix}${String(seq).padStart(2, "0")}`;
      if (!usedSet.has(fallback.toLowerCase())) {
        return fallback;
      }
      seq++;
    }
    return `${tier3Prefix}${Date.now()}`;
  }

  function resolveSyntheticNetbiosDomain(origDomain, usedSet) {
    const upperOrig = origDomain.toUpperCase();
    const occupiedDomains = new Set();
    for (const m of (vaultMappings || [])) {
      if (!m || !m.original || !m.pseudonym || m.pseudonym === "=") continue;
      if (m.original.toUpperCase() === upperOrig && !m.pseudonym.includes("\\")) {
        return m.pseudonym.toUpperCase();
      }
      if (m.original.includes("\\") && m.pseudonym.includes("\\")) {
        const [mOrigDom] = m.original.split("\\");
        const [mPseudoDom] = m.pseudonym.split("\\");
        if (mOrigDom.toUpperCase() === upperOrig) {
          return mPseudoDom.toUpperCase();
        }
        occupiedDomains.add(mPseudoDom.toUpperCase());
      }
    }
    const freeDomains = EN_NETBIOS_DOMAINS.filter(d => !occupiedDomains.has(d) && !usedSet.has(d.toLowerCase()));
    if (freeDomains.length > 0) {
      return freeDomains[Math.floor(Math.random() * freeDomains.length)];
    }
    return `CORP${Math.floor(Math.random() * 89 + 10)}`;
  }

  function resolveSyntheticAtDomain(origDomain, isUpn) {
    const lowerOrig = (origDomain || "").toLowerCase();
    for (const m of (vaultMappings || [])) {
      if (!m || !m.original || !m.pseudonym || m.pseudonym === "=") continue;
      if (m.original.toLowerCase() === lowerOrig && m.pseudonym.includes(".")) {
        return m.pseudonym.toLowerCase();
      }
      if (m.original.includes("@") && m.pseudonym.includes("@")) {
        const origDom = m.original.split("@")[1]?.toLowerCase();
        const pseudoDom = m.pseudonym.split("@")[1]?.toLowerCase();
        if (origDom === lowerOrig && pseudoDom) {
          return pseudoDom;
        }
      }
    }
    return isUpn ? "contoso.local" : "example.com";
  }

  function generateUniquePhone(raw, usedSet) {
    const template = raw && /\d/.test(raw) ? raw : "+1 555 014 8290";
    for (let attempt = 0; attempt < 80; attempt++) {
      let digitIdx = 0;
      const hasPlus34 = template.replace(/\s+/g, "").startsWith("+34");
      let out = "";
      for (let i = 0; i < template.length; i++) {
        const ch = template[i];
        if (ch >= "0" && ch <= "9") {
          if (hasPlus34 && digitIdx < 2) {
            out += ch;
          } else if (digitIdx === (hasPlus34 ? 2 : 0) && "6789".includes(ch)) {
            out += ch;
          } else {
            out += String(Math.floor(Math.random() * 10));
          }
          digitIdx++;
        } else {
          out += ch;
        }
      }
      if (out !== raw && !usedSet.has(out.toLowerCase())) {
        return out;
      }
    }
    return `+1-555-${Math.floor(1000000 + Math.random() * 8999999)}`;
  }

  function autoGeneratePseudonym(val, typeOrCategory) {
    const raw = (val || "").trim();
    const usedSet = getUsedPseudonymsLowerSet();
    const resolved = ["Auto", "Identity", "Network"].includes(typeOrCategory)
      ? inferPairDetectorInfo(raw, typeOrCategory, newPairManualOverride).resolvedType
      : (typeOrCategory === "IP" ? (raw.includes(":") ? "IPv6" : "IPv4") : typeOrCategory);

    if (resolved === "IPv4") {
      const hasEscapes = raw.includes("\\.");
      const cleanRaw = raw.replace(/\\/g, "");
      const parts = cleanRaw.split(".").filter(Boolean);
      const isPrivate = parts.length === 4 && (parts[0] === "10" || parts[0] === "192" || parts[0] === "172");
      for (let i = 0; i < 80; i++) {
        const o2 = Math.floor(Math.random() * 253 + 1);
        const o3 = Math.floor(Math.random() * 253 + 1);
        const o4 = Math.floor(Math.random() * 253 + 1);
        const ip = isPrivate
          ? `10.${o2}.${o3}.${o4}`
          : `${Math.floor(Math.random() * 210 + 11)}.${o2}.${o3}.${o4}`;
        const formatted = hasEscapes ? ip.replace(/\./g, "\\.") : ip;
        if (formatted !== raw && !usedSet.has(formatted.toLowerCase())) return formatted;
      }
    }

    if (resolved === "IPv6") {
      const hex = () => Math.floor(Math.random() * 0xffff).toString(16).padStart(4, "0");
      for (let i = 0; i < 64; i++) {
        const candidate = `fd${hex().substring(0, 2)}:${hex()}:${hex()}::${hex()}`;
        if (!usedSet.has(candidate.toLowerCase())) return candidate;
      }
    }

    if (resolved === "Username") {
      // Caso 1: Usuario de dominio NetBIOS / Active Directory (DOMAIN\user o DOMAIN\PC01$)
      if (raw.includes("\\")) {
        const [origDom, origUser = ""] = raw.split("\\");
        const synDom = resolveSyntheticNetbiosDomain(origDom, usedSet);
        const isMachine = origUser.endsWith("$");
        if (isMachine) {
          for (let i = 1; i < 999; i++) {
            const candidate = `${synDom}\\WS${String(Math.floor(Math.random() * 899 + 100))}$`;
            if (!usedSet.has(candidate.toLowerCase())) return candidate;
          }
        }
        const domainCandidates = EN_USER_HANDLES.map(h => `${synDom}\\${h}`);
        return pickUniqueFromListOrEscalate(
          domainCandidates,
          () => {
            const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)][0].toLowerCase();
            const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)].toLowerCase();
            const num = String(Math.floor(Math.random() * 89 + 10));
            return `${synDom}\\${fn}${ln}${num}`;
          },
          `${synDom}\\jdoe_`,
          usedSet
        );
      }

      // Caso 2: Cuenta de dominio UPN (user@corp.local / user@domain)
      if (raw.includes("@")) {
        const origDom = raw.split("@")[1] || "contoso.local";
        const synDom = resolveSyntheticAtDomain(origDom, true);
        const upnCandidates = EN_USER_HANDLES.map(h => `${h}@${synDom}`);
        return pickUniqueFromListOrEscalate(
          upnCandidates,
          () => {
            const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)].toLowerCase();
            const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)].toLowerCase();
            return `${fn}.${ln}${Math.floor(Math.random() * 89 + 10)}@${synDom}`;
          },
          `jdoe_`,
          usedSet
        );
      }

      // Caso 3: Cuenta simple (preservando prefijo svc_ / adm_ si existe)
      const prefixMatch = raw.match(/^(svc[_-]|adm[_-]|admin[_-])/i);
      const prefix = prefixMatch ? prefixMatch[1].toLowerCase() : "";
      const baseHandles = EN_USER_HANDLES.map(h => `${prefix}${h}`);
      return pickUniqueFromListOrEscalate(
        baseHandles,
        () => {
          const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)][0].toLowerCase();
          const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)].toLowerCase();
          const num = String(Math.floor(Math.random() * 900 + 100));
          return `${prefix}${fn}${ln}${num}`;
        },
        `${prefix}jdoe_`,
        usedSet
      );
    }

    if (resolved === "PersonName") {
      const words = raw ? raw.split(/\s+/).filter(Boolean) : ["John", "Doe"];
      const letters = Array.from(raw).filter(c => /\p{L}/u.test(c));
      const isAllCaps = letters.length >= 2 && letters.every(c => /\p{Lu}/u.test(c));
      const applyCase = (s) => (isAllCaps ? s.toUpperCase() : s);

      if (words.length === 1) {
        const singlePool = [...EN_FIRST_NAMES, ...EN_LAST_NAMES].map(applyCase);
        return pickUniqueFromListOrEscalate(
          singlePool,
          () => {
            const base = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)];
            const mid = EN_MIDDLE_INITIALS[Math.floor(Math.random() * EN_MIDDLE_INITIALS.length)];
            return applyCase(`${base}_${mid}`);
          },
          applyCase("Oliver_"),
          usedSet
        );
      }

      // 2 o más palabras -> Nombre completo en inglés (Nivel 1: First Last; Nivel 2: First M. Last)
      const tier1FullNames = [];
      for (let i = 0; i < 48; i++) {
        const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)];
        const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)];
        tier1FullNames.push(applyCase(`${fn} ${ln}`));
      }
      // Si los 48 aleatorios colisionan, barrer sistemáticamente las 1.024 combinaciones antes de pasar a Nivel 2
      const freeSample = tier1FullNames.filter(n => !usedSet.has(n.toLowerCase()));
      if (freeSample.length > 0) {
        return freeSample[0];
      }
      for (const fn of EN_FIRST_NAMES) {
        for (const ln of EN_LAST_NAMES) {
          const full = applyCase(`${fn} ${ln}`);
          if (!usedSet.has(full.toLowerCase())) return full;
        }
      }
      return pickUniqueFromListOrEscalate(
        [],
        () => {
          const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)];
          const mid = EN_MIDDLE_INITIALS[Math.floor(Math.random() * EN_MIDDLE_INITIALS.length)];
          const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)];
          return applyCase(`${fn} ${mid}. ${ln}`);
        },
        applyCase("Oliver Carter "),
        usedSet
      );
    }

    if (resolved === "Address") {
      const tier1Addresses = [];
      for (let i = 0; i < 48; i++) {
        const num = Math.floor(Math.random() * 900 + 100);
        const st = EN_STREET_NAMES[Math.floor(Math.random() * EN_STREET_NAMES.length)];
        const sfx = EN_STREET_SUFFIXES[Math.floor(Math.random() * EN_STREET_SUFFIXES.length)];
        tier1Addresses.push(`${num} ${st} ${sfx}`);
      }
      return pickUniqueFromListOrEscalate(
        tier1Addresses,
        () => {
          const num = Math.floor(Math.random() * 900 + 100);
          const st = EN_STREET_NAMES[Math.floor(Math.random() * EN_STREET_NAMES.length)];
          const sfx = EN_STREET_SUFFIXES[Math.floor(Math.random() * EN_STREET_SUFFIXES.length)];
          const aptNum = Math.floor(Math.random() * 40 + 1);
          const aptLet = "ABCDEF"[Math.floor(Math.random() * 6)];
          return `${num} ${st} ${sfx}, Apt ${aptNum}${aptLet}`;
        },
        "742 Evergreen Terrace, Unit ",
        usedSet
      );
    }

    if (resolved === "Telephone") {
      return generateUniquePhone(raw, usedSet);
    }

    if (resolved === "Email") {
      const origDom = raw.includes("@") ? raw.split("@")[1] : "example.com";
      const safeDom = resolveSyntheticAtDomain(origDom, false);
      const emailCandidates = EN_USER_HANDLES.map(h => `${h}@${safeDom}`);
      return pickUniqueFromListOrEscalate(
        emailCandidates,
        () => {
          const fn = EN_FIRST_NAMES[Math.floor(Math.random() * EN_FIRST_NAMES.length)].toLowerCase();
          const ln = EN_LAST_NAMES[Math.floor(Math.random() * EN_LAST_NAMES.length)].toLowerCase();
          return `${fn}.${ln}${Math.floor(Math.random() * 89 + 10)}@${safeDom}`;
        },
        `user_`,
        usedSet
      );
    }

    if (resolved === "DomainFqdn") {
      for (let i = 0; i < 64; i++) {
        const randHex = Math.floor(Math.random() * 0xffffffff).toString(16).padStart(8, "0");
        const candidate = `service-${randHex}.example.com`;
        if (!usedSet.has(candidate.toLowerCase())) return candidate;
      }
    }

    if (resolved === "SpanishDniNie") {
      const letters = "TRWAGMYFPDXBNJZSQVHLCKE";
      for (let i = 0; i < 64; i++) {
        const num = Math.floor(Math.random() * 89999999 + 10000000);
        const candidate = `${num}${letters[num % 23]}`;
        if (candidate !== raw.toUpperCase() && !usedSet.has(candidate.toLowerCase())) return candidate;
      }
    }

    if (resolved === "CreditCard") {
      for (let i = 0; i < 64; i++) {
        const p2 = Math.floor(Math.random() * 8999 + 1000);
        const p3 = Math.floor(Math.random() * 8999 + 1000);
        const candidate = `4532-${p2}-****-${p3}`;
        if (!usedSet.has(candidate.toLowerCase())) return candidate;
      }
    }

    if (resolved === "GuidUuid") {
      const rand4 = () => Math.floor(Math.random() * 0xffff).toString(16).padStart(4, "0");
      for (let i = 0; i < 64; i++) {
        const candidate = `${rand4()}${rand4()}-${rand4()}-4${rand4().substring(1)}-a${rand4().substring(1)}-${rand4()}${rand4()}${rand4()}`;
        if (!usedSet.has(candidate.toLowerCase())) return candidate;
      }
    }

    for (let i = 0; i < 64; i++) {
      const randHex = Math.random().toString(16).substring(2, 10).toUpperCase();
      const candidate = `Token_${randHex}`;
      if (!usedSet.has(candidate.toLowerCase())) return candidate;
    }
    return `Token_${Date.now().toString(16).toUpperCase()}`;
  }

  function openAddPairModal() {
    newPairOriginal = "";
    newPairType = "Auto";
    newPairManualOverride = "";
    newPairPseudoManuallyEdited = false;
    newPairDetectionConfirmed = false;
    newPairPseudo = "";
    showAddPairModal = true;
  }

  function handleAddPairOriginalInput() {
    newPairDetectionConfirmed = false;
    if (!newPairPseudoManuallyEdited) {
      newPairPseudo = newPairOriginal.trim()
        ? autoGeneratePseudonym(newPairOriginal, newPairType)
        : "";
    }
  }

  function handleAddPairCategoryChange() {
    newPairManualOverride = "";
    newPairDetectionConfirmed = false;
    if (!newPairPseudoManuallyEdited) {
      newPairPseudo = autoGeneratePseudonym(newPairOriginal, newPairType);
    }
  }

  function handleAddPairOverrideChange(e) {
    newPairManualOverride = e.currentTarget.value;
    newPairDetectionConfirmed = false;
    newPairPseudoManuallyEdited = false;
    newPairPseudo = autoGeneratePseudonym(newPairOriginal, newPairType);
  }

  function handleAddPairPseudoManualInput() {
    newPairPseudoManuallyEdited = newPairPseudo.trim().length > 0;
  }

  function regenerateAddPairPseudo() {
    newPairPseudoManuallyEdited = false;
    newPairPseudo = autoGeneratePseudonym(newPairOriginal, newPairType);
  }

  async function loadDetectorLearning() {
    try {
      const res = await invokeTauri("get_detector_learning");
      if (res && res.store) {
        detectorLearningStore = res.store;
        detectorLearningPath = res.file_path || "";
      }
    } catch (e) {
      console.warn("Failed to load detector learning store:", e);
    }
  }

  async function confirmCurrentPairDetection() {
    if (!newPairOriginal.trim()) return;
    const { resolvedType, autoPredicted } = inferPairDetectorInfo(newPairOriginal, newPairType, newPairManualOverride);
    try {
      const res = await invokeTauri("record_detector_feedback", {
        rawValue: newPairOriginal.trim(),
        autoPredicted,
        userConfirmed: resolvedType
      });
      if (res && res.store) {
        detectorLearningStore = res.store;
        detectorLearningPath = res.file_path || detectorLearningPath;
      }
      newPairDetectionConfirmed = true;
      statusMessage = `${tr("status.pattern_learned_ok")} (${getFriendlyDetectorLabel(resolvedType)}).`;
    } catch (e) {
      console.warn("Failed to record detector learning:", e);
    }
  }

  function openLearningReviewModal() {
    selectedLearningSkeletons = (detectorLearningStore?.rules || []).map(r => r.skeleton_compact);
    learningCopiedFlash = false;
    showLearningReviewModal = true;
  }

  $: previewFilteredLearningObject = {
    schema_version: detectorLearningStore?.schema_version || 1,
    app_version: detectorLearningStore?.app_version || appVersion,
    os_family: detectorLearningStore?.os_family || "linux",
    rules: (detectorLearningStore?.rules || []).filter(r => selectedLearningSkeletons.includes(r.skeleton_compact))
  };

  $: previewShareableLearningJson = JSON.stringify(previewFilteredLearningObject, null, 2);

  async function handleCopyLearningJson() {
    try {
      await navigator.clipboard.writeText(previewShareableLearningJson);
      learningCopiedFlash = true;
      statusMessage = tr("status.learning_json_copied");
      setTimeout(() => { learningCopiedFlash = false; }, 2000);
    } catch (e) {
      notifyAlert(`${tr("status.copy_error")} ${e}`);
    }
  }

  async function handleSaveLearningJsonFile() {
    try {
      const dest = await save({
        defaultPath: "lexishield_detector_learning.json",
        filters: [{ name: tr("dialogs.filter_learning"), extensions: ["json"] }]
      });
      if (!dest) return;
      const outPath = await invokeTauri("export_detector_learning", {
        destPath: dest,
        selectedSkeletons: selectedLearningSkeletons
      });
      statusMessage = `${tr("status.learning_exported")} ${outPath}`;
    } catch (e) {
      notifyAlert(`${tr("status.learning_export_error")} ${e}`);
    }
  }

  async function handleSubmitLearningToGitHub() {
    if (previewFilteredLearningObject.rules.length === 0) return;
    const title = `[Detector Calibration] Structural patterns proposal (v${appVersion})`;
    const fullBody = [
      "### Detector Calibration Proposal (Zero-PII)",
      "",
      "Attached user-reviewed masked structural patterns to refine LexiShield auto-detection (no real data or local paths):",
      "",
      "```json",
      previewShareableLearningJson,
      "```"
    ].join("\n");

    let targetUrl = `${GITHUB_REPO_ISSUES_NEW}?title=${encodeURIComponent(title)}&body=${encodeURIComponent(fullBody)}`;
    let usedClipboardFallback = false;

    if (targetUrl.length > 5800) {
      try {
        await navigator.clipboard.writeText(previewShareableLearningJson);
        usedClipboardFallback = true;
      } catch (_) {}
      const compactBody = [
        "### Detector Calibration Proposal (Zero-PII)",
        "",
        `Large set of **${previewFilteredLearningObject.rules.length} structural rules** (copied automatically to clipboard due to browser URL length limit).`,
        "",
        "Please paste the reviewed JSON below with `Ctrl+V`:",
        "",
        "```json",
        "// Press Ctrl+V here to paste the reviewed JSON",
        "```"
      ].join("\n");
      targetUrl = `${GITHUB_REPO_ISSUES_NEW}?title=${encodeURIComponent(title)}&body=${encodeURIComponent(compactBody)}`;
    }

    try {
      await openUrl(targetUrl);
      statusMessage = usedClipboardFallback
        ? tr("status.github_opening_fallback")
        : tr("status.github_opening_direct");
    } catch (e) {
      notifyAlert(`${tr("status.browser_open_error")} ${e}`);
    }
  }

  async function handleDeleteLearningRule(skeletonCompact) {
    try {
      const res = await invokeTauri("clear_detector_learning", { skeletonCompact });
      if (res && res.store) {
        detectorLearningStore = res.store;
        selectedLearningSkeletons = selectedLearningSkeletons.filter(s => s !== skeletonCompact);
      }
    } catch (e) {
      notifyAlert(`${tr("status.learning_delete_error")} ${e}`);
    }
  }

  async function handleClearAllLearning() {
    if (!await askConfirm(tr("status.learning_clear_confirm"))) return;
    try {
      const res = await invokeTauri("clear_detector_learning", { skeletonCompact: null });
      if (res && res.store) {
        detectorLearningStore = res.store;
        selectedLearningSkeletons = [];
        statusMessage = tr("status.learning_reset_ok");
      }
    } catch (e) {
      notifyAlert(`${tr("status.learning_delete_error")} ${e}`);
    }
  }

  async function handleAddPairSubmit() {
    if (!newPairOriginal.trim() || !newPairPseudo.trim()) {
      notifyAlert(tr("status.pair_inputs_required"));
      return;
    }
    if (hasDuplicatePseudonym(newPairOriginal.trim(), newPairPseudo.trim())) {
      notifyAlert(tr("status.duplicate_pseudonym_error"));
      return;
    }
    const { resolvedType, autoPredicted } = inferPairDetectorInfo(
      newPairOriginal,
      newPairType,
      newPairManualOverride
    );
    try {
      const updated = await invokeTauri("update_mapping_pair", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        original: newPairOriginal.trim(),
        pseudonym: newPairPseudo.trim(),
        detectorType: resolvedType
      });
      if (newPairManualOverride && !newPairDetectionConfirmed) {
        try {
          const learnRes = await invokeTauri("record_detector_feedback", {
            rawValue: newPairOriginal.trim(),
            autoPredicted,
            userConfirmed: resolvedType
          });
          if (learnRes && learnRes.store) {
            detectorLearningStore = learnRes.store;
            detectorLearningPath = learnRes.file_path || detectorLearningPath;
          }
        } catch (learnErr) {
          console.warn("Failed to record learning feedback:", learnErr);
        }
      }
      vaultMappings = updated;
      showAddPairModal = false;
      newPairOriginal = "";
      newPairPseudo = "";
      newPairManualOverride = "";
      newPairPseudoManuallyEdited = false;
      newPairDetectionConfirmed = false;
      statusMessage = `${tr("status.pair_added_ok")} (${getFriendlyDetectorLabel(resolvedType)}).`;
    } catch (e) {
      notifyAlert(`${tr("status.pair_add_error")} ${e}`);
    }
  }

  function startInlineEditPair(item) {
    editingPairOriginal = item.original;
    editingPairPseudo = item.pseudonym;
  }

  async function saveInlineEditPair(item) {
    if (hasDuplicatePseudonym(item.original, editingPairPseudo)) {
      notifyAlert(tr("status.duplicate_pseudonym_error"));
      return;
    }
    try {
      const updated = await invokeTauri("update_mapping_pair", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        original: item.original,
        pseudonym: editingPairPseudo.trim(),
        detectorType: item.detector_type
      });
      vaultMappings = updated;
      editingPairOriginal = null;
      statusMessage = tr("status.pair_updated_ok");
    } catch (e) {
      notifyAlert(`${tr("status.pair_update_error")} ${e}`);
    }
  }

  async function deleteSinglePair(original) {
    if (!await askConfirm(`${tr("status.pair_delete_confirm")} '${original}'`)) return;
    try {
      const updated = await invokeTauri("delete_mapping_pairs", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        originals: [original]
      });
      vaultMappings = updated;
      statusMessage = `${tr("status.pair_deleted_ok")} '${original}'`;
    } catch (e) {
      notifyAlert(`${tr("status.pair_delete_error")} ${e}`);
    }
  }

  async function handleToggleOmitPair(item) {
    const isCurrentlyOmitted = item.omitted || item.pseudonym === "=";
    const newPseudo = isCurrentlyOmitted ? `[TOKEN_${Math.floor(0x1000 + Math.random() * 0xEFFF).toString(16).toUpperCase()}]` : "=";
    try {
      const updated = await invokeTauri("update_mapping_pair", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        original: item.original,
        pseudonym: newPseudo,
        detectorType: item.detector_type
      });
      vaultMappings = updated;
      statusMessage = isCurrentlyOmitted
        ? tr("status.all_reactivated_protect")
        : tr("status.all_marked_omit");
    } catch (e) {
      notifyAlert(`${tr("status.pair_update_error")} ${e}`);
    }
  }

  async function handleBatchOmitPairs(shouldOmit) {
    if (selectedPairKeys.length === 0) return;
    try {
      const byOriginal = new Map(vaultMappings.map(m => [m.original, m]));
      const updates = selectedPairKeys.map(orig => {
        const found = byOriginal.get(orig);
        const newPseudo = shouldOmit
          ? "="
          : `[TOKEN_${Math.floor(0x1000 + Math.random() * 0xEFFF).toString(16).toUpperCase()}]`;
        return {
          original: orig,
          pseudonym: newPseudo,
          detector_type: found?.detector_type || null
        };
      });
      vaultMappings = await invokeTauri("batch_update_mapping_pairs", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        updates
      });
      selectedPairKeys = [];
      statusMessage = shouldOmit
        ? tr("status.all_marked_omit")
        : tr("status.all_reactivated_protect");
    } catch (e) {
      notifyAlert(`${tr("status.pair_update_error")} ${e}`);
    }
  }

  async function deleteSelectedPairs() {
    if (selectedPairKeys.length === 0) return;
    if (!await askConfirm(`${tr("status.pairs_batch_delete_confirm")} (${selectedPairKeys.length})`)) return;
    try {
      const updated = await invokeTauri("delete_mapping_pairs", {
        vaultPath: pairsSelectedVault || vaultPath,
        password: password || null,
        originals: selectedPairKeys
      });
      vaultMappings = updated;
      selectedPairKeys = [];
      statusMessage = tr("status.pairs_batch_deleted_ok");
    } catch (e) {
      notifyAlert(`${tr("status.pair_delete_error")} ${e}`);
    }
  }

  function toggleSelectAllPairs() {
    if (selectedPairKeys.length === filteredPairs.length) {
      selectedPairKeys = [];
    } else {
      selectedPairKeys = filteredPairs.map(p => p.original);
    }
  }

  $: selectedPairKeysSet = new Set(selectedPairKeys);

  $: filteredPairs = (() => {
    const searchLower = pairSearch.trim().toLowerCase();
    const filtered = vaultMappings.filter(item => {
      const matchesSearch = !searchLower ||
        item.original.toLowerCase().includes(searchLower) ||
        item.pseudonym.toLowerCase().includes(searchLower);
      const matchesType = pairTypeFilter === "all" || getDetectorName(item.detector_type) === pairTypeFilter;
      const isIgnored = item.omitted || item.pseudonym === "=";
      const matchesVisibility =
        pairVisibilityFilter === "all" ||
        (pairVisibilityFilter === "ignored" && isIgnored) ||
        (pairVisibilityFilter === "protected" && !isIgnored);
      return matchesSearch && matchesType && matchesVisibility;
    });
    if (!pairSortKey) return filtered;
    const dir = pairSortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      let va = "";
      let vb = "";
      if (pairSortKey === "type") {
        va = (a.omitted || a.pseudonym === "=") ? tr("pairs.status_ignored") : getFriendlyDetectorLabel(a.detector_type);
        vb = (b.omitted || b.pseudonym === "=") ? tr("pairs.status_ignored") : getFriendlyDetectorLabel(b.detector_type);
      } else if (pairSortKey === "original") {
        va = a.original;
        vb = b.original;
      } else if (pairSortKey === "protected") {
        va = a.pseudonym;
        vb = b.pseudonym;
      }
      return dir * va.localeCompare(vb, undefined, { sensitivity: "base" });
    });
  })();

  $: {
    // Reiniciar paginación en RAM al cambiar filtros u ordenación
    void pairSearch;
    void pairTypeFilter;
    void pairVisibilityFilter;
    void pairSortKey;
    void pairSortDir;
    pairsRenderLimit = PAIRS_CHUNK_SIZE;
  }

  $: visiblePairs = filteredPairs.slice(0, pairsRenderLimit);

  function loadMorePairsChunk() {
    if (pairsRenderLimit < filteredPairs.length) {
      pairsRenderLimit = Math.min(filteredPairs.length, pairsRenderLimit + PAIRS_CHUNK_SIZE);
    }
  }

  function observePairsLoadMore(node) {
    if (typeof IntersectionObserver === "undefined") return {};
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some(e => e.isIntersecting)) {
          loadMorePairsChunk();
        }
      },
      { rootMargin: "200px" }
    );
    observer.observe(node);
    return {
      destroy() {
        observer.disconnect();
      }
    };
  }

  // Operaciones de la Pestaña Bóvedas y Backups
  async function refreshVaultsList() {
    try {
      allVaultsList = await invokeTauri("list_all_vaults");
    } catch (e) {
      console.warn("Failed to list vaults:", e);
    }
  }

  async function handleCreateVaultSubmit() {
    if (!newVaultName.trim()) {
      notifyAlert(tr("status.vault_name_required"));
      setTimeout(() => {
        const el = document.getElementById("create-vault-name-input");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
      return;
    }
    const pwd = newVaultPassword.trim();
    if (!pwd) {
      notifyAlert(tr("status.vault_pwd_mandatory_alert"));
      setTimeout(() => {
        const el = document.getElementById("create-vault-pwd-input");
        if (el) {
          el.focus();
          if (typeof el.select === "function") el.select();
        }
      }, 50);
      return;
    }
    try {
      const createdPath = await invokeTauri("create_vault_file", {
        name: newVaultName.trim(),
        password: pwd
      });
      showCreateVaultModal = false;
      newVaultName = "";
      newVaultPassword = "";
      statusMessage = `${tr("status.vault_created_ok")} ${createdPath}`;
      await refreshVaultsList();
      await checkAndLoadVault(createdPath, pwd);
    } catch (e) {
      notifyAlert(`${tr("status.vault_create_error")} ${e}`);
    }
  }

  function openRenameVault(vault) {
    renameOldVaultName = vault.name;
    renameNewVaultName = vault.name;
    showRenameVaultModal = true;
  }

  function openVaultPasswordModal(vault) {
    vaultPasswordTarget = vault;
    vaultCurrentPassword = "";
    vaultNewPassword = "";
    vaultConfirmPassword = "";
    vaultPasswordError = "";
    showVaultPasswordModal = true;
  }

  async function handleVaultPasswordSubmit() {
    if (!vaultPasswordTarget) return;
    vaultPasswordError = "";
    const curr = vaultCurrentPassword.trim();
    const next = vaultNewPassword.trim();
    const confirmNext = vaultConfirmPassword.trim();

    if (vaultPasswordTarget.is_encrypted && !curr) {
      vaultPasswordError = tr("modals.vault_pwd_current_required");
      return;
    }
    if (!next) {
      vaultPasswordError = tr("modals.vault_pwd_new_required");
      return;
    }
    if (next !== confirmNext) {
      vaultPasswordError = tr("modals.vault_pwd_mismatch");
      return;
    }

    changingVaultPassword = true;
    try {
      const updatedPath = await invokeTauri("change_vault_password_file", {
        name: vaultPasswordTarget.name,
        currentPassword: vaultPasswordTarget.is_encrypted ? curr : null,
        newPassword: next
      });
      if (vaultPasswordTarget.path === vaultPath || updatedPath === vaultPath) {
        password = next;
        isVaultEncrypted = true;
      }
      showVaultPasswordModal = false;
      vaultCurrentPassword = "";
      vaultNewPassword = "";
      vaultConfirmPassword = "";
      statusMessage = `${tr("status.vault_pwd_updated_ok")} '${vaultPasswordTarget.name}'`;
      await refreshVaultsList();
    } catch (e) {
      vaultPasswordError = `${tr("status.vault_pwd_update_error")} ${e}`;
    } finally {
      changingVaultPassword = false;
    }
  }

  async function handleRenameVaultSubmit() {
    if (!renameNewVaultName.trim() || renameNewVaultName === renameOldVaultName) {
      showRenameVaultModal = false;
      return;
    }
    try {
      const renamedPath = await invokeTauri("rename_vault_file", {
        oldName: renameOldVaultName,
        newName: renameNewVaultName.trim()
      });
      showRenameVaultModal = false;
      statusMessage = `${tr("status.vault_renamed_ok")} ${renamedPath}`;
      await refreshVaultsList();
    } catch (e) {
      notifyAlert(`${tr("status.vault_rename_error")} ${e}`);
    }
  }

  async function handleDeleteVault(vault) {
    if (!await askConfirm(`${tr("status.vault_delete_confirm")} '${vault.name}'`)) return;
    try {
      await invokeTauri("delete_vault_file", { name: vault.name });
      statusMessage = `${tr("status.vault_deleted_ok")} '${vault.name}'`;
      await refreshVaultsList();
    } catch (e) {
      notifyAlert(`${tr("status.vault_delete_error")} ${e}`);
    }
  }

  async function handleExportVault(vault) {
    try {
      const dest = await save({
        defaultPath: vault.name,
        filters: [{ name: tr("dialogs.filter_vault"), extensions: ["lexi"] }]
      });
      if (!dest) return;
      await invokeTauri("export_vault_file", { name: vault.name, destPath: dest });
      statusMessage = `${tr("status.vault_exported_ok")} ${dest}`;
    } catch (e) {
      notifyAlert(`${tr("status.vault_export_error")} ${e}`);
    }
  }

  async function handleImportVault() {
    try {
      const src = await open({
        filters: [{ name: tr("dialogs.filter_vault"), extensions: ["lexi", "json"] }],
        multiple: false
      });
      if (!src) return;
      const importedPath = await invokeTauri("import_vault_file", { srcPath: src, name: null });
      statusMessage = `${tr("status.vault_imported_ok")} ${importedPath}`;
      await refreshVaultsList();
    } catch (e) {
      notifyAlert(`${tr("status.vault_import_error")} ${e}`);
    }
  }

  async function handleRestoreVaultBak(vaultName) {
    if (!await askConfirm(`${tr("status.vault_restore_bak_confirm")} '${vaultName}'`)) return;
    try {
      const restored = await invokeTauri("restore_vault_backup_file", { name: vaultName });
      statusMessage = `${tr("status.vault_restored_bak_ok")} '${vaultName}'`;
      await refreshVaultsList();
      if (vaultPath && vaultPath.endsWith(vaultName)) {
        await checkAndLoadVault(restored, password || null);
      }
    } catch (e) {
      notifyAlert(`${tr("status.backup_restore_error")} ${e}`);
    }
  }

  async function handleCreateBackup() {
    try {
      const dest = await save({
        defaultPath: `backup_lexishield_${Date.now()}.tar.bz2`,
        filters: [{ name: "Bzip2 Backup", extensions: ["tar.bz2", "lexibak"] }]
      });
      if (!dest) return;
      backupStatus = tr("common.loading");
      const res = await invokeTauri("create_backup_file", {
        outputPath: dest,
        password: backupPassword.trim() || null
      });
      showBackupModal = false;
      backupPassword = "";
      statusMessage = `${tr("status.backup_saved_ok")} ${res}`;
    } catch (e) {
      notifyAlert(`${tr("status.backup_create_error")} ${e}`);
    }
  }

  async function handleRestoreBackup() {
    try {
      const src = await open({
        filters: [{ name: tr("dialogs.filter_backups"), extensions: ["tar.bz2", "bz2", "lexibak", "tar"] }],
        multiple: false
      });
      if (!src) return;
      if (!await askConfirm(`${tr("status.backup_restore_confirm")} '${src}'`)) return;
      
      let pwd = null;
      // Probar si requiere contraseña
      try {
        const count = await invokeTauri("restore_backup_file", { inputPath: src, password: null });
        statusMessage = `${tr("status.backup_restored_ok")} (${count}).`;
        await refreshVaultsList();
        await loadSettings();
      } catch (err) {
        if (String(err).includes("contraseña") || String(err).toLowerCase().includes("password")) {
          pwd = prompt(tr("status.backup_pwd_prompt"));
          if (pwd !== null) {
            const count = await invokeTauri("restore_backup_file", { inputPath: src, password: pwd });
            statusMessage = `${tr("status.backup_restored_ok")} (${count}).`;
            await refreshVaultsList();
            await loadSettings();
          }
        } else {
          notifyAlert(`${tr("status.backup_restore_error")} ${err}`);
        }
      }
    } catch (e) {
      notifyAlert(`${tr("status.backup_restore_error")} ${e}`);
    }
  }

  // Operaciones de Portapapeles
  async function handleClearClipboard() {
    try {
      await invokeTauri("clear_system_clipboard");
      statusMessage = tr("status.clipboard_cleared_ok");
    } catch (e) {
      statusMessage = `${tr("status.clipboard_clear_error")} ${e}`;
    }
  }

  function toggleWatchMode() {
    isWatching = !isWatching;
    if (isWatching) {
      statusMessage = watchDirection === "obfuscate"
        ? tr("status.watch_started_protect")
        : tr("status.watch_started_restore");
      startWatchPolling();
    } else {
      if (watchPollInterval) clearInterval(watchPollInterval);
      watchPollInterval = null;
      statusMessage = tr("status.watch_stopped");
    }
  }

  function startWatchPolling() {
    if (watchPollInterval) clearInterval(watchPollInterval);
    watchPollInterval = setInterval(async () => {
      try {
        const text = await invokeTauri("get_system_clipboard");
        if (clipboardError) clipboardError = null;
        if (text && text.trim() && text !== lastSeenClipboard) {
          lastSeenClipboard = text;
          if (watchDirection === "obfuscate") {
            const watchPref = appConfig?.gui?.studio_paste_encoded_mode || "clear";
            const res = await invokeTauri("obfuscate_content", {
              text,
              formatStr: "auto",
              vaultPath: vaultPath || null,
              password: password || null,
              encodedMode: watchPref === "reencode" ? "reencode" : "expand_clear",
              mergeChunks: watchPref === "merge"
            });
            if (res.obfuscated_text !== text) {
              lastSeenClipboard = res.obfuscated_text;
              await invokeTauri("set_system_clipboard", { text: res.obfuscated_text });
              
              // Extraer tokens detectados
              const detectedTokens = (res.mappings || []).filter(m => text.includes(m.original));
              clipboardEvents = [
                {
                  id: Date.now() + Math.random(),
                  timestamp: new Date().toLocaleTimeString(),
                  direction: "obfuscate",
                  originalText: text,
                  transformedText: res.obfuscated_text,
                  tokens: detectedTokens,
                  count: res.report?.replacements_applied || detectedTokens.length
                },
                ...clipboardEvents.slice(0, 49)
              ];

              triggerClipboardNotification(`${tr("status.clip_protected_toast")} (${detectedTokens.length})`, detectedTokens.length, false);
              scheduleAutoClearIfNeeded();
            } else {
              // Texto copiado sin tokens confidenciales reconocidos
              clipboardEvents = [
                {
                  id: Date.now() + Math.random(),
                  timestamp: new Date().toLocaleTimeString(),
                  direction: "obfuscate",
                  originalText: text,
                  transformedText: text,
                  tokens: [],
                  count: 0
                },
                ...clipboardEvents.slice(0, 49)
              ];
              triggerClipboardNotification(tr("status.clip_verified_zero"), 0, false);
            }
          } else {
            const res = await invokeTauri("deobfuscate_content", {
              text,
              formatStr: "auto",
              vaultPath: vaultPath || null,
              password: password || null,
              customMappings: null
            });
            if (res.deobfuscated_text !== text) {
              lastSeenClipboard = res.deobfuscated_text;
              await invokeTauri("set_system_clipboard", { text: res.deobfuscated_text });
              
              const detectedTokens = (res.mappings || []).filter(m => text.includes(m.pseudonym));
              clipboardEvents = [
                {
                  id: Date.now() + Math.random(),
                  timestamp: new Date().toLocaleTimeString(),
                  direction: "deobfuscate",
                  originalText: text,
                  transformedText: res.deobfuscated_text,
                  tokens: detectedTokens,
                  count: res.report?.replacements_applied || detectedTokens.length
                },
                ...clipboardEvents.slice(0, 49)
              ];

              triggerClipboardNotification(`${tr("status.clip_restored_toast")} (${detectedTokens.length})`, detectedTokens.length, true);
              scheduleAutoClearIfNeeded();
            } else {
              // Texto copiado sin tokens seudónimos para revertir
              clipboardEvents = [
                {
                  id: Date.now() + Math.random(),
                  timestamp: new Date().toLocaleTimeString(),
                  direction: "deobfuscate",
                  originalText: text,
                  transformedText: text,
                  tokens: [],
                  count: 0
                },
                ...clipboardEvents.slice(0, 49)
              ];
              triggerClipboardNotification(tr("status.clip_verified_zero"), 0, true);
            }
          }
        }
      } catch (e) {
        clipboardError = String(e);
        statusMessage = `⚠️ ${tr("tabs.watch")}: ${String(e)}`;
      }
    }, 300);
  }

  function sendSystemNotification(title, body) {
    try {
      if (typeof window !== "undefined" && "Notification" in window) {
        if (Notification.permission === "granted") {
          new Notification(title, { body, icon: "/icons/32x32.png" });
        } else if (Notification.permission !== "denied") {
          Notification.requestPermission().then(permission => {
            if (permission === "granted") {
              new Notification(title, { body, icon: "/icons/32x32.png" });
            }
          });
        }
      }
    } catch (e) {
      console.warn("Failed to dispatch native system notification:", e);
    }
  }

  function triggerClipboardNotification(msg, count = 0, isDeobfuscate = false) {
    statusMessage = `📋 ${msg}`;
    if (count > 0) {
      showClipboardToast(msg, count, isDeobfuscate);
    }
    const notifyType = appConfig?.gui?.clipboard?.notification_type || "native";
    if (notifyType === "native" || notifyType === "toast") {
      sendSystemNotification("LexiShield", msg);
    }
    if (notifyType === "visual_flash") {
      clipboardFlash = true;
      setTimeout(() => { clipboardFlash = false; }, 400);
    }
  }

  function scheduleAutoClearIfNeeded() {
    if (appConfig?.gui?.clipboard?.auto_clear_enabled) {
      const secs = appConfig?.gui?.clipboard?.auto_clear_seconds || 5;
      if (autoClearTimer) clearTimeout(autoClearTimer);
      autoClearTimer = setTimeout(async () => {
        await handleClearClipboard();
      }, secs * 1000);
    }
  }

  // Operaciones de Depuración
  async function toggleDebugMode() {
    try {
      debugMode = await invokeTauri("set_debug_mode_command", { enabled: !debugMode });
      statusMessage = debugMode ? tr("status.debug_enabled") : tr("status.debug_disabled");
      if (debugMode) fetchDebugLogs();
    } catch (e) {
      statusMessage = `${tr("common.error")}: ${e}`;
    }
  }

  async function fetchDebugLogs() {
    try {
      debugLogs = await invokeTauri("get_debug_logs", { limit: 500 });
    } catch (e) {}
  }

  async function clearDebugLogs() {
    try {
      await invokeTauri("clear_debug_logs");
      debugLogs = [];
      statusMessage = tr("status.logs_cleared");
    } catch (e) {}
  }

  function copyDebugLogs() {
    if (debugLogs.length === 0) return;
    const text = debugLogs.map(l => `[${l.timestamp} ${l.level} ${l.target}] ${l.message}`).join("\n");
    navigator.clipboard.writeText(text);
    statusMessage = tr("status.logs_copied");
  }

  function openLogsModal() {
    showLogsModal = true;
    fetchDebugLogs();
    if (!logPollingInterval) {
      logPollingInterval = setInterval(fetchDebugLogs, 1500);
    }
  }

  function closeLogsModal() {
    showLogsModal = false;
    if (logPollingInterval) {
      clearInterval(logPollingInterval);
      logPollingInterval = null;
    }
  }

  // Cálculo Dinámico del Comando CLI Equivalente en Vivo
  $: currentCliCommand = (() => {
    const vaultArg = vaultPath ? ` -m "${vaultPath}"` : "";
    const cleanArg = cleanCache ? " --clean-cache" : "";
    const copyArg = copyMode ? ` --copy --suffix "${copySuffix}"` : "";
    const pwdArg = password ? ` -p "***"` : "";
    const encArg = studioEncodedViewMode === "clear"
      ? " --encoded-mode clear"
      : studioEncodedViewMode === "merge"
      ? " --encoded-mode clear --merge-chunks"
      : "";

    if (activeTab === "studio") {
      if (studioSubView === "audit") {
        const recArg = recursiveScan ? " -r" : " --no-recursive";
        const noGitArg = noGitIgnoreScan ? " --no-git-ignore" : "";
        return `lexishield scan -i "<ruta>"${recArg}${noGitArg}${vaultArg}`;
      }
      return `lexishield protect -f ${selectedFormat}${encArg}${vaultArg}${cleanArg}${copyArg}${pwdArg}`;
    } else if (activeTab === "pairs") {
      return `lexishield dict list${vaultArg}`;
    } else if (activeTab === "vaults") {
      return `lexishield vault list`;
    } else if (activeTab === "watch") {
      const cliDir = watchDirection === "obfuscate" ? "protect" : "restore";
      return `lexishield watch -d ${cliDir} -f ${selectedFormat}${vaultArg}`;
    } else if (activeTab === "config") {
      return `lexishield config show`;
    }
    return "lexishield --help";
  })();

  function copyCurrentCliCommand() {
    navigator.clipboard.writeText(currentCliCommand);
    statusMessage = tr("status.cli_copied");
  }
</script>

<main class="h-screen w-screen flex flex-col overflow-hidden select-none bg-slate-100 dark:bg-brand-bg text-slate-800 dark:text-slate-100 font-sans transition-colors duration-200 {clipboardFlash ? 'ring-4 ring-primary-400 ring-inset' : ''}">
  
  <!-- CABECERA PRINCIPAL / NAVEGACIÓN -->
  <header class="h-14 border-b border-slate-200 dark:border-white/10 px-4 flex items-center justify-between bg-white/80 dark:bg-brand-surface/60 backdrop-blur-md z-20 shrink-0">
    <div class="flex items-center gap-3">
      <div class="w-8 h-8 rounded-lg overflow-hidden flex items-center justify-center p-0.5 bg-slate-100/80 dark:bg-white/5 border border-slate-200 dark:border-white/10 shadow-sm shrink-0">
        <img src="/icon.png" alt="LexiShield Logo" class="w-full h-full object-contain filter drop-shadow-[0_1px_2px_rgba(0,0,0,0.15)]" />
      </div>
      <div>
        <h1 class="text-sm font-bold tracking-tight text-slate-900 dark:text-white flex items-center gap-2">
          LexiShield
          <span class="text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-primary-500/10 text-primary-700 dark:text-primary-400 border border-primary-500/20">v{appVersion}</span>
        </h1>
      </div>
    </div>

    <!-- PESTAÑAS PRINCIPALES -->
    <nav class="flex items-center gap-1 bg-slate-200/90 dark:bg-slate-950/80 p-1 rounded-xl border border-slate-300 dark:border-white/10 text-xs font-semibold shadow-inner">
      {#if appConfig.gui.tabs.show_studio}
        <button
          on:click={() => (activeTab = "studio")}
          class="px-3 py-1.5 rounded-lg transition duration-150 flex items-center gap-1.5 {activeTab === 'studio' ? 'bg-white dark:bg-primary-500/20 text-slate-950 dark:text-primary-300 border border-slate-200 dark:border-primary-500/40 shadow-sm font-bold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-950 dark:hover:text-white border border-transparent'}"
          title={$t ? $t('tabs.studio_tooltip') : ''}
        >
          {#if toolbarButtonStyle !== 'text_only'}<span>✨</span>{/if}
          {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('tabs.studio') : ''}</span>{/if}
        </button>
      {/if}

      {#if appConfig.gui.tabs.show_pairs}
        <button
          on:click={() => { activeTab = "pairs"; loadPairsForVault(vaultPath); }}
          class="px-3 py-1.5 rounded-lg transition duration-150 flex items-center gap-1.5 {activeTab === 'pairs' ? 'bg-white dark:bg-primary-500/20 text-slate-950 dark:text-primary-300 border border-slate-200 dark:border-primary-500/40 shadow-sm font-bold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-950 dark:hover:text-white border border-transparent'}"
          title={$t ? $t('tabs.pairs_tooltip') : ''}
        >
          {#if toolbarButtonStyle !== 'text_only'}<span>📑</span>{/if}
          {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('tabs.pairs') : ''} ({vaultMappings.length})</span>{/if}
        </button>
      {/if}

      {#if appConfig.gui.tabs.show_vaults}
        <button
          on:click={() => { activeTab = "vaults"; refreshVaultsList(); }}
          class="px-3 py-1.5 rounded-lg transition duration-150 flex items-center gap-1.5 {activeTab === 'vaults' ? 'bg-white dark:bg-primary-500/20 text-slate-950 dark:text-primary-300 border border-slate-200 dark:border-primary-500/40 shadow-sm font-bold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-950 dark:hover:text-white border border-transparent'}"
          title={$t ? $t('tabs.vaults_tooltip') : ''}
        >
          {#if toolbarButtonStyle !== 'text_only'}<span>🗄️</span>{/if}
          {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('tabs.vaults') : ''}</span>{/if}
        </button>
      {/if}

      {#if appConfig.gui.tabs.show_watch}
        <button
          on:click={() => (activeTab = "watch")}
          class="px-3 py-1.5 rounded-lg transition duration-150 flex items-center gap-1.5 {activeTab === 'watch' ? 'bg-white dark:bg-primary-500/20 text-slate-950 dark:text-primary-300 border border-slate-200 dark:border-primary-500/40 shadow-sm font-bold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-950 dark:hover:text-white border border-transparent'}"
          title={$t ? $t('tabs.watch_tooltip') : ''}
        >
          {#if toolbarButtonStyle !== 'text_only'}<span>📋</span>{/if}
          {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('tabs.watch') : ''}</span>{/if}
        </button>
      {/if}
    </nav>

    <!-- ACCIONES DE CABECERA (TIER 1 UNIVERSAL) -->
    <div class="flex items-center gap-2">
      <!-- Indicador de Bóveda Activa y Desbloqueo -->
      <button
        on:click={() => {
          if (isVaultEncrypted && !isVaultUnlocked) {
            unlockTargetVault = vaultPath;
            showUnlockModal = true;
          }
        }}
        class="text-xs px-2.5 py-1 rounded-lg border font-mono flex items-center gap-1.5 transition {isVaultEncrypted ? (isVaultUnlocked ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-600 dark:text-emerald-400' : 'bg-amber-500/10 border-amber-500/30 text-amber-600 dark:text-amber-400 animate-pulse') : 'bg-slate-200 dark:bg-white/5 border-slate-300 dark:border-white/10 text-slate-700 dark:text-slate-300'}"
        title={vaultPath || ($t ? $t('header.vault_default') : '')}
      >
        <span>{isVaultEncrypted ? (isVaultUnlocked ? `🔓 ${$t ? $t('header.vault_unlocked') : ''}` : `🔒 ${$t ? $t('header.vault_locked') : ''}`) : `📄 ${$t ? $t('header.vault_plain') : ''}`}</span>
      </button>

      <!-- Botón Configuración -->
      <button
        on:click={() => (activeTab = "config")}
        class="px-2.5 py-1 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {activeTab === 'config' ? 'bg-primary-500/20 border-primary-500/40 text-primary-600 dark:text-primary-400' : 'bg-slate-200 dark:bg-white/5 border-slate-300 dark:border-white/10 text-slate-600 dark:text-slate-400 hover:text-slate-950 dark:hover:text-white'}"
        title={$t ? $t('header.options_tooltip') : ''}
      >
        {#if toolbarButtonStyle !== 'text_only'}<span>⚙️</span>{/if}
        {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('header.options') : ''}</span>{/if}
      </button>

      <!-- Botón Tema Claro/Oscuro -->
      <button
        on:click={toggleTheme}
        class="px-2.5 py-1 rounded-xl text-xs bg-slate-200 dark:bg-white/5 hover:bg-slate-300 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 border border-slate-300 dark:border-white/10 flex items-center justify-center gap-1.5 transition font-semibold"
        title={$t ? $t('header.theme_toggle') : ''}
      >
        {#if toolbarButtonStyle !== 'text_only'}<span>{darkMode ? "☀️" : "🌙"}</span>{/if}
        {#if toolbarButtonStyle !== 'icons_only'}<span>{darkMode ? ($t ? $t('header.theme_light') : '') : ($t ? $t('header.theme_dark') : '')}</span>{/if}
      </button>

      <!-- Botón Ayuda Global Contextual Fijo (A la derecha del todo) -->
      <button
        on:click={() => openHelp(activeTab)}
        class="px-2.5 py-1 rounded-xl text-xs bg-slate-200 dark:bg-white/5 hover:bg-slate-300 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 border border-slate-300 dark:border-white/10 flex items-center justify-center gap-1.5 transition font-semibold"
        title={$t ? $t('header.help_tooltip') : ''}
      >
        {#if toolbarButtonStyle !== 'text_only'}<span>❔</span>{/if}
        {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('header.help') : ''}</span>{/if}
      </button>
    </div>
  </header>

  <!-- CONTENIDO DINÁMICO POR PESTAÑA -->
  <div class="flex-1 overflow-auto p-4 flex flex-col min-h-0">
    {#if activeTab === "studio"}
      <!-- VISTA STUDIO UNIFICADA (TRANSFORMACIÓN + AUDITORÍA) -->
      <div in:fade={{ duration: 150 }} class="flex-1 flex flex-col gap-4 min-h-0">
        <!-- Barra Superior Minimalista de Transformación con Controles Rápidos -->
        <div class="bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 px-4 py-2 flex items-center justify-between gap-3 shadow-sm text-xs flex-wrap">
          <!-- Grupo Izquierdo: Conmutador Editor / Markdown o Volver si está en auditoría -->
          {#if studioSubView === "transform"}
            <div class="flex items-center gap-1 p-0.5 bg-slate-100 dark:bg-slate-900/60 rounded-xl border border-slate-200 dark:border-white/5 text-[11px]">
              <button
                type="button"
                on:click={() => (studioUnifiedViewMode = "editor")}
                class="px-2.5 py-1 rounded-lg font-semibold transition flex items-center gap-1 {studioUnifiedViewMode === 'editor' ? 'bg-white dark:bg-brand-surface text-primary-600 dark:text-primary-300 shadow-xs border border-slate-200/50 dark:border-white/10' : 'text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
                title={$t ? $t('studio.view_editor_tooltip') : ''}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>📄</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('studio.view_editor') : ''}</span>{/if}
              </button>
              <button
                type="button"
                on:click={selectMarkdownViewMode}
                class="px-2.5 py-1 rounded-lg font-semibold transition flex items-center gap-1 {studioUnifiedViewMode === 'markdown' ? 'bg-white dark:bg-brand-surface text-primary-600 dark:text-primary-300 shadow-xs border border-slate-200/50 dark:border-white/10' : 'text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
                title={$t ? $t('studio.view_markdown_tooltip') : ''}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>👁️</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('studio.view_markdown') : ''}</span>{/if}
              </button>
            </div>
          {:else}
            <button
              type="button"
              on:click={() => { isEditingInput = false; isEditingOutput = false; studioSubView = "transform"; }}
              class="px-3 py-1 rounded-xl text-xs font-bold bg-primary-600 hover:bg-primary-500 text-slate-950 transition flex items-center gap-1.5 shadow-sm"
              title={$t ? $t('studio.view_return_tooltip') : ''}
            >
              <span>✨</span>
              <span>{$t ? $t('studio.view_return') : ''}</span>
            </button>
          {/if}

          <!-- Grupo Derecho: Acciones de Sesión y Ergonomía (Tier 2 Contextual de Transformación) -->
          <div class="flex items-center gap-2 flex-wrap">
            {#if encodedPasteResult && encodedPasteResult.blocks_decoded > 0}
              <div class="flex items-center gap-0.5 p-0.5 bg-amber-500/10 dark:bg-amber-500/15 rounded-xl border border-amber-500/30 text-[11px]" title={$t ? $t('studio.encoded_detected_tooltip') : ''}>
                <button
                  type="button"
                  on:click={() => applyStudioEncodedViewMode("clear")}
                  class="px-2 py-0.5 rounded-lg font-semibold transition flex items-center gap-1 {studioEncodedViewMode === 'clear' ? 'bg-white dark:bg-slate-900 text-amber-700 dark:text-amber-300 shadow-xs border border-amber-500/30 font-bold' : 'text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white'}"
                  title={$t ? $t('studio.encoded_clear_tooltip') : ''}
                >
                  <span>🔓</span>
                  <span>{$t ? $t('studio.encoded_clear') : ''} ({encodedPasteResult.blocks_decoded})</span>
                </button>
                {#if encodedPasteResult.multipart_groups_merged > 0 && encodedPasteResult.merged_chunks_text}
                  <button
                    type="button"
                    on:click={() => applyStudioEncodedViewMode("merge")}
                    class="px-2 py-0.5 rounded-lg font-semibold transition flex items-center gap-1 {studioEncodedViewMode === 'merge' ? 'bg-white dark:bg-slate-900 text-amber-700 dark:text-amber-300 shadow-xs border border-amber-500/30 font-bold' : 'text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white'}"
                    title={$t ? $t('studio.encoded_merge_tooltip') : ''}
                  >
                    <span>🧩</span>
                    <span>{$t ? $t('studio.encoded_merge') : ''}</span>
                  </button>
                {/if}
                <button
                  type="button"
                  on:click={() => applyStudioEncodedViewMode("reencode")}
                  class="px-2 py-0.5 rounded-lg font-semibold transition flex items-center gap-1 {studioEncodedViewMode === 'reencode' ? 'bg-white dark:bg-slate-900 text-amber-700 dark:text-amber-300 shadow-xs border border-amber-500/30 font-bold' : 'text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white'}"
                  title={$t ? $t('studio.encoded_reencode_tooltip') : ''}
                >
                  <span>📦</span>
                  <span>{$t ? $t('studio.encoded_reencode') : ''}</span>
                </button>
              </div>
            {/if}

            <!-- Botón Limpiar Todo (Tier 2) -->
            <button
              type="button"
              on:click={() => {
                if (inputText || outputText) {
                  pushToSessionHistory("clear");
                  inputText = "";
                  outputText = "";
                  rawEncodedPasteBuffer = "";
                  encodedPasteResult = null;
                  statusMessage = tr("status.panels_cleared");
                }
              }}
              disabled={!inputText && !outputText}
              class="px-2.5 py-1 bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-300 rounded-xl border border-slate-200 dark:border-white/10 font-semibold transition flex items-center gap-1.5 shadow-xs text-xs disabled:opacity-40 disabled:cursor-not-allowed"
              title={$t ? $t('studio.clear_all_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>🗑️</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span class="hidden sm:inline">{$t ? $t('studio.clear_all') : ''}</span>{/if}
            </button>

            <!-- Botón Modo Privacidad / Desenfoque de Pantalla (Tier 2 Transformación) -->
            <button
              type="button"
              on:click={() => {
                appConfig.gui.privacy_blur = !appConfig.gui.privacy_blur;
                saveSettings();
              }}
              class="px-2.5 py-1 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {privacyBlur ? 'bg-indigo-500/20 border-indigo-500/40 text-indigo-600 dark:text-indigo-400 font-bold' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
              title={privacyBlur ? ($t ? $t('studio.privacy_tooltip_active') : '') : ($t ? $t('studio.privacy_tooltip_inactive') : '')}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>{privacyBlur ? "🙈" : "👁️"}</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span class="hidden sm:inline">{privacyBlur ? ($t ? $t('studio.privacy_active') : '') : ($t ? $t('studio.privacy_inactive') : '')}</span>{/if}
            </button>

            <!-- Botón Insignias / Badges de Tokens -->
            <button
              type="button"
              on:click={toggleTokenBadges}
              class="px-2.5 py-1 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {showTokenBadges ? 'bg-primary-500/20 border-primary-500/40 text-primary-600 dark:text-primary-400 font-bold shadow-xs' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-400 hover:text-slate-700 dark:hover:text-slate-300'}"
              title={showTokenBadges ? ($t ? $t('studio.badges_tooltip_active') : '') : ($t ? $t('studio.badges_tooltip_inactive') : '')}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>🏷️</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span class="hidden sm:inline">{$t ? $t('studio.badges_btn') : ''}</span>{/if}
            </button>

            <!-- Botón Conmutable de Auto-copiado -->
            <button
              type="button"
              on:click={() => {
                autoCopyToClipboard = !autoCopyToClipboard;
                statusMessage = autoCopyToClipboard
                  ? tr("status.autocopy_on")
                  : tr("status.autocopy_off");
              }}
              class="px-2.5 py-1 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {autoCopyToClipboard ? 'bg-primary-500/20 border-primary-500/40 text-primary-600 dark:text-primary-400 font-bold shadow-xs' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-400 hover:text-slate-700 dark:hover:text-slate-300'}"
              title={autoCopyToClipboard ? ($t ? $t('studio.autocopy_tooltip_active') : '') : ($t ? $t('studio.autocopy_tooltip_inactive') : '')}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>{autoCopyToClipboard ? "📋" : "📄"}</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span class="hidden sm:inline">{$t ? $t('studio.autocopy_btn') : ''}</span>{/if}
            </button>

            <!-- Botón Historial de Sesión -->
            <button
              type="button"
              on:click={() => (showSessionHistoryModal = true)}
              class="px-2.5 py-1 bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-300 rounded-xl border border-slate-200 dark:border-white/10 font-semibold transition flex items-center gap-1.5 shadow-xs text-xs"
              title={$t ? $t('studio.history_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>⏱️</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span class="hidden sm:inline">{$t ? $t('studio.history_btn') : ''}</span>{/if}
              {#if sessionHistory.length > 0}
                <span class="px-1.5 py-0.2 rounded-full text-[10px] bg-primary-500 text-slate-950 font-bold">
                  {sessionHistory.length}
                </span>
              {/if}
            </button>
          </div>
        </div>

        {#if studioSubView === "transform"}
          {#if studioToast}
            <div in:slide={{ duration: 150 }} out:fade={{ duration: 150 }} class="p-3 bg-emerald-500/15 dark:bg-emerald-500/20 border border-emerald-500/40 text-emerald-800 dark:text-emerald-200 rounded-xl flex items-center justify-between gap-3 shadow-md text-xs font-semibold">
              <div class="flex items-center gap-2">
                <span class="text-base">✅</span>
                <span>{studioToast.message}</span>
              </div>
              <div class="flex items-center gap-2">
                <button
                  type="button"
                  on:click={() => {
                    activeTab = "pairs";
                    loadPairsForVault(vaultPath);
                  }}
                  class="px-2.5 py-1 bg-emerald-600 hover:bg-emerald-500 text-white dark:text-slate-950 font-bold rounded-lg text-xs transition"
                >
                  🔍 {$t ? $t('studio.view_tokens') : ''}
                </button>
                <button type="button" on:click={() => (studioToast = null)} class="text-emerald-600 dark:text-emerald-400 hover:text-emerald-900 dark:hover:text-white px-2 py-0.5 rounded text-xs font-bold" title={$t ? $t('studio.close_notice') : ''}>✕</button>
              </div>
            </div>
          {/if}

          {#if !dismissedTips.studio}
            <div in:slide={{ duration: 150 }} class="p-3.5 bg-gradient-to-r from-primary-500/10 via-brand-surface/40 to-primary-500/5 rounded-2xl border border-primary-500/20 flex items-center justify-between gap-3 text-xs shadow-sm">
              <div class="flex items-center gap-3">
                <span class="text-base shrink-0">✨</span>
                <p class="text-slate-700 dark:text-slate-300">
                  <strong class="text-primary-600 dark:text-primary-400">{$t ? $t('studio.how_to_title') : ''}</strong> {$t ? $t('studio.how_to_text') : ''}
                </p>
              </div>
              <div class="flex items-center gap-2 shrink-0">
                <button on:click={() => openHelp('studio')} class="text-[11px] font-bold text-primary-600 dark:text-primary-400 hover:underline">{$t ? $t('studio.see_details') : ''}</button>
                <button on:click={() => dismissTip('studio')} class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-xs px-2 py-0.5 rounded hover:bg-black/5 dark:hover:bg-white/5" title={$t ? $t('studio.dismiss_tip') : ''}>✕</button>
              </div>
            </div>
          {/if}

          <!-- Paneles de Texto claro y Texto protegido con Puente Central -->
          <div class="flex-1 min-w-0 flex flex-col md:flex-row gap-3 min-h-0 items-stretch relative">
            <!-- Panel Izquierdo: Texto claro -->
            <div class="flex-1 min-w-0 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border {deobfuscateSuccessFlash ? 'border-emerald-500/80 ring-2 ring-emerald-500/40 shadow-emerald-500/20' : studioDirection === 'obfuscate' ? 'border-primary-500/60 shadow-md ring-1 ring-primary-500/20' : 'border-slate-200 dark:border-white/10'} p-4 flex flex-col min-h-0 frosted-card transition duration-150">
              <div class="flex items-center justify-between pb-2 border-b border-slate-200 dark:border-white/5 mb-2 gap-2 flex-wrap">
                <div class="flex items-center gap-2">
                  <span class="text-xs font-bold text-slate-800 dark:text-slate-200 uppercase tracking-wider flex items-center gap-1.5">
                    <span>📥</span> {$t ? $t('studio.panel_clear') : ''}
                  </span>
                </div>
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="text-[10px] font-mono text-slate-400">
                    {inputLinesCount} {$t ? $t('studio.unit_lines') : ''} · {inputCharCount} {$t ? $t('studio.unit_chars') : ''} · {inputSizeKB}
                  </span>
                  <button
                    on:click={savePlainDecodedFromStudio}
                    disabled={!inputText}
                    class="flex items-center gap-1 px-2 py-0.5 rounded text-xs font-semibold transition text-amber-600 dark:text-amber-400 hover:bg-amber-500/10 disabled:opacity-40"
                    title={$t ? $t('studio.save_plain_decoded_tooltip') : ''}
                  >
                    <span>📄</span> {$t ? $t('studio.save_plain_decoded_btn') : ''}
                  </button>
                  <button
                    on:click={copyInputWithFeedback}
                    disabled={!inputText}
                    class="flex items-center gap-1 px-2.5 py-0.5 rounded text-xs font-semibold transition {copiedInputFlash ? 'bg-emerald-500/20 text-emerald-600 dark:text-emerald-400 font-bold border border-emerald-500/30' : 'text-primary-600 dark:text-primary-400 hover:bg-primary-500/10'} disabled:opacity-40"
                    title={$t ? $t('studio.copy_clear_tooltip') : ''}
                  >
                    {#if copiedInputFlash}
                      <span>✓</span> {$t ? $t('common.success') : ''}
                    {:else}
                      <span>📋</span> {$t ? $t('studio.btn_copy') : ''}
                    {/if}
                  </button>
                </div>
              </div>
              <div class="flex-1 min-w-0 flex overflow-hidden rounded-xl border border-slate-200 dark:border-white/5 bg-slate-50 dark:bg-slate-950/60 focus-within:ring-1 focus-within:ring-primary-500">
                {#if studioUnifiedViewMode === "markdown"}
                  <div class="flex-1 w-full min-w-0 max-w-full p-4 overflow-y-auto overflow-x-hidden select-text prose dark:prose-invert max-w-none text-xs leading-relaxed font-sans whitespace-pre-wrap break-words smooth-scroll-tokens">
                    {@html renderMarkdownPreview(inputText)}
                  </div>
                {:else if showTokenBadges && !isEditingInput && inputText.trim()}
                  <div
                    role="button"
                    tabindex="0"
                    on:click={focusInputEditor}
                    on:keydown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        focusInputEditor();
                      }
                    }}
                    class="flex-1 w-full min-w-0 max-w-full p-3 {editorFontSizeClass} font-mono leading-5 overflow-y-auto overflow-x-hidden select-text whitespace-pre-wrap break-words {privacyBlur ? 'privacy-blurred' : ''} smooth-scroll-tokens cursor-text focus:outline-none focus:ring-2 focus:ring-primary-500"
                    title={$t ? $t('studio.click_to_edit') : ''}
                  >
                    {@html highlightedInputHtml}
                  </div>
                {:else}
                  <pre
                    bind:this={inputGutterEl}
                    class="select-none py-3 px-2 text-right font-mono {editorFontSizeClass} leading-5 text-slate-400 dark:text-slate-600 bg-slate-100/70 dark:bg-slate-900/60 border-r border-slate-200 dark:border-white/5 overflow-hidden min-w-[2.8rem] m-0"
                    aria-hidden="true"
                  >{inputGutterText}</pre>
                  <textarea
                    bind:this={inputTextAreaEl}
                    bind:value={inputText}
                    on:paste={handleClearTextPaste}
                    on:input={() => { if (!isPastingInput) isEditingInput = true; studioDirection = "obfuscate"; }}
                    on:focus={() => { if (!isPastingInput) isEditingInput = true; if (inputText.trim()) studioDirection = "obfuscate"; }}
                    on:blur={() => { isEditingInput = false; }}
                    on:scroll={(e) => { if (inputGutterEl) inputGutterEl.scrollTop = e.currentTarget.scrollTop; }}
                    placeholder={$t ? $t('studio.input_placeholder') : ''}
                    class="flex-1 w-full bg-transparent p-3 {editorFontSizeClass} font-mono leading-5 text-slate-900 dark:text-slate-100 placeholder-slate-400 focus:outline-none resize-none overflow-auto select-text whitespace-pre {privacyBlur ? 'privacy-blurred' : ''} smooth-scroll-tokens"
                  ></textarea>
                {/if}
              </div>
            </div>

            <!-- Puente Central Direccional entre Paneles -->
            <div class="flex md:flex-col items-center justify-center gap-2 py-1 md:py-0 shrink-0">
              {#if studioDirection === "obfuscate"}
                <button
                  on:click={handleObfuscate}
                  disabled={loading || !inputText.trim()}
                  class="px-4 py-2.5 bg-gradient-to-r from-primary-600 to-primary-400 hover:from-primary-500 hover:to-primary-300 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20 transition duration-150 flex items-center justify-center gap-1.5 disabled:opacity-40 disabled:cursor-not-allowed group text-sm"
                  title={$t ? $t('studio.btn_protect_title') : ''}
                  aria-label={$t ? $t('studio.btn_protect_title') : ''}
                >
                  {#if loading}
                    <span class="animate-spin">⏳</span>
                  {:else}
                    <span class="text-base">🛡️</span>
                  {/if}
                  <span class="font-extrabold group-hover:translate-x-0.5 transition">➔</span>
                </button>
              {:else}
                <button
                  on:click={handleDeobfuscate}
                  disabled={loading || !outputText.trim()}
                  class="px-4 py-2.5 bg-gradient-to-r from-primary-600 to-primary-400 hover:from-primary-500 hover:to-primary-300 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20 transition duration-150 flex items-center justify-center gap-1.5 disabled:opacity-40 disabled:cursor-not-allowed group text-sm"
                  title={$t ? $t('studio.btn_restore_title') : ''}
                  aria-label={$t ? $t('studio.btn_restore_title') : ''}
                >
                  {#if loading}
                    <span class="animate-spin">⏳</span>
                  {:else}
                    <span class="font-extrabold group-hover:-translate-x-0.5 transition">⮜</span>
                  {/if}
                  <span class="text-base">🔄</span>
                </button>
              {/if}
            </div>

            <!-- Panel Derecho: Texto protegido -->
            <div class="flex-1 min-w-0 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border {studioDirection === 'deobfuscate' ? 'border-primary-500/60 shadow-md ring-1 ring-primary-500/20' : 'border-slate-200 dark:border-white/10'} p-4 flex flex-col min-h-0 frosted-card transition duration-150">
              <div class="flex items-center justify-between pb-2 border-b border-slate-200 dark:border-white/5 mb-2 gap-2 flex-wrap">
                <div class="flex items-center gap-2">
                  <span class="text-xs font-bold text-slate-800 dark:text-slate-200 uppercase tracking-wider flex items-center gap-1.5">
                    <span>🛡️</span> {$t ? $t('studio.panel_protected') : ''}
                  </span>
                </div>
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="text-[10px] font-mono text-slate-400">
                    {outputLinesCount} {$t ? $t('studio.unit_lines') : ''} · {outputCharCount} {$t ? $t('studio.unit_chars') : ''} · {outputSizeKB}
                  </span>
                  <button
                    on:click={copyOutputWithFeedback}
                    disabled={!outputText}
                    class="flex items-center gap-1 px-2.5 py-0.5 rounded text-xs font-semibold transition {copiedOutputFlash ? 'bg-emerald-500/20 text-emerald-600 dark:text-emerald-400 font-bold border border-emerald-500/30' : 'text-primary-600 dark:text-primary-400 hover:bg-primary-500/10'} disabled:opacity-40"
                    title={$t ? $t('studio.copy_protected_tooltip') : ''}
                  >
                    {#if copiedOutputFlash}
                      <span>✓</span> {$t ? $t('common.success') : ''}
                    {:else}
                      <span>📋</span> {$t ? $t('studio.btn_copy') : ''}
                    {/if}
                  </button>
                </div>
              </div>
              <div class="flex-1 min-w-0 flex overflow-hidden rounded-xl border border-slate-200 dark:border-white/5 bg-slate-50 dark:bg-slate-950/60 focus-within:ring-1 focus-within:ring-primary-500">
                {#if studioUnifiedViewMode === "markdown"}
                  <div class="flex-1 w-full min-w-0 max-w-full p-4 overflow-y-auto overflow-x-hidden select-text prose dark:prose-invert max-w-none text-xs leading-relaxed font-sans whitespace-pre-wrap break-words smooth-scroll-tokens">
                    {@html renderMarkdownPreview(outputText)}
                  </div>
                {:else if showTokenBadges && !isEditingOutput && outputText.trim()}
                  <div
                    role="button"
                    tabindex="0"
                    on:click={focusOutputEditor}
                    on:keydown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        focusOutputEditor();
                      }
                    }}
                    class="flex-1 w-full min-w-0 max-w-full p-3 {editorFontSizeClass} font-mono leading-5 overflow-y-auto overflow-x-hidden select-text whitespace-pre-wrap break-words smooth-scroll-tokens cursor-text focus:outline-none focus:ring-2 focus:ring-primary-500"
                    title={$t ? $t('studio.click_to_edit') : ''}
                  >
                    {@html highlightedOutputHtml}
                  </div>
                {:else}
                  <pre
                    bind:this={outputGutterEl}
                    class="select-none py-3 px-2 text-right font-mono {editorFontSizeClass} leading-5 text-slate-400 dark:text-slate-600 bg-slate-100/70 dark:bg-slate-900/60 border-r border-slate-200 dark:border-white/5 overflow-hidden min-w-[2.8rem] m-0"
                    aria-hidden="true"
                  >{outputGutterText}</pre>
                  <textarea
                    bind:this={outputTextAreaEl}
                    bind:value={outputText}
                    on:paste={handleProtectedTextPaste}
                    on:input={() => { if (!isPastingOutput) isEditingOutput = true; studioDirection = "deobfuscate"; }}
                    on:focus={() => { if (!isPastingOutput) isEditingOutput = true; if (outputText.trim()) studioDirection = "deobfuscate"; }}
                    on:blur={() => { isEditingOutput = false; }}
                    on:scroll={(e) => { if (outputGutterEl) outputGutterEl.scrollTop = e.currentTarget.scrollTop; }}
                    placeholder={$t ? $t('studio.output_placeholder') : ''}
                    class="flex-1 w-full bg-transparent p-3 {editorFontSizeClass} font-mono leading-5 text-slate-900 dark:text-slate-100 placeholder-slate-400 focus:outline-none resize-none overflow-auto select-text whitespace-pre smooth-scroll-tokens"
                  ></textarea>
                {/if}
              </div>
            </div>
          </div>

        {:else if studioSubView === "audit"}
          <!-- SUB-VISTA INSPECCIÓN PREVIA DE TOKENS -->
          <div in:fade={{ duration: 150 }} class="flex-1 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 p-5 flex flex-col min-h-0 shadow-lg">
            <div class="flex flex-wrap items-center justify-between gap-4 mb-3 pb-2 border-b border-slate-200 dark:border-white/5">
              <div>
                <h2 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                  <span>🔍</span> {$t ? $t('audit.title') : ''}
                </h2>
                <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('audit.subtitle') : ''}</p>
              </div>
              
              <div class="flex items-center gap-3">
                <button
                  on:click={() => { isEditingInput = false; isEditingOutput = false; studioSubView = "transform"; }}
                  class="px-4 py-2 bg-gradient-to-r from-primary-600 to-primary-400 hover:from-primary-500 hover:to-primary-300 text-slate-950 text-xs font-bold rounded-xl transition duration-150 shadow-md shadow-primary-500/20 flex items-center gap-1.5"
                  title={$t ? $t('studio.view_return_tooltip') : ''}
                >
                  <span>✨</span> {$t ? $t('studio.view_return') : ''}
                </button>
              </div>
            </div>

            {#if detectedItems.length === 0 && !isScanningDirectory}
              <div class="flex-1 flex flex-col items-center justify-center text-center p-8 border border-dashed border-slate-200 dark:border-white/10 rounded-2xl bg-slate-50/50 dark:bg-slate-900/30">
                <span class="text-3xl mb-2">✨</span>
                <p class="text-xs font-bold text-slate-800 dark:text-slate-200 mb-1">
                  {$t ? $t('audit.empty_title') : ''}
                </p>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 max-w-sm mb-4">
                  {$t ? $t('audit.empty_desc') : ''}
                </p>
                <button
                  on:click={() => { isEditingInput = false; isEditingOutput = false; studioSubView = "transform"; }}
                  class="px-4 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 rounded-xl font-bold text-xs transition flex items-center gap-1.5 shadow-md shadow-primary-500/20"
                >
                  <span>✨</span> {$t ? $t('studio.view_return') : ''}
                </button>
              </div>
            {/if}

            {#if isScanningDirectory}
              <div in:fade={{ duration: 150 }} class="mb-4 p-4 bg-primary-500/10 border border-primary-500/30 rounded-xl flex flex-wrap items-center justify-between gap-4 text-xs">
                <div class="flex items-center gap-3 min-w-0 flex-1">
                  <div class="w-8 h-8 rounded-lg bg-primary-500/20 text-primary-500 flex items-center justify-center animate-spin text-base">
                    ⏳
                  </div>
                  <div class="min-w-0 flex-1">
                    <div class="font-bold text-slate-900 dark:text-white flex items-center gap-2">
                      <span>{$t ? $t('audit.scanning_folder') : ''}</span>
                      <span class="inline-block w-2 h-2 rounded-full bg-primary-500 animate-ping"></span>
                    </div>
                    <div class="text-[11px] font-mono text-slate-700 dark:text-slate-300 truncate font-semibold" title={scanCurrentFile}>
                      📄 {scanCurrentFile}
                    </div>
                  </div>
                </div>

                <div class="flex items-center gap-4 text-xs font-mono">
                  <span class="text-slate-700 dark:text-slate-300">{$t ? $t('audit.files_label') : ''} <strong class="text-primary-600 dark:text-primary-400 font-bold">{scanFilesCount}</strong></span>
                  <span class="text-slate-700 dark:text-slate-300">{$t ? $t('audit.entities_label') : ''} <strong class="text-amber-600 dark:text-amber-400 font-bold">{scanEntitiesCount}</strong></span>
                  
                  <button
                    on:click={cancelScan}
                    class="px-3 py-1.5 bg-rose-500/10 hover:bg-rose-500/20 text-rose-600 dark:text-rose-400 font-bold rounded-lg border border-rose-500/20 transition flex items-center gap-1"
                  >
                    <span>🛑</span> {$t ? $t('common.cancel') : ''}
                  </button>
                </div>
              </div>
            {:else if auditSummary}
              <div class="mb-4 p-3 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 flex flex-wrap items-center justify-between gap-3 text-xs">
                <div class="flex items-center gap-2">
                  <span class="text-slate-500">{$t ? $t('audit.source_scanned') : ''}</span>
                  <span class="font-mono text-slate-800 dark:text-slate-200 font-semibold truncate max-w-sm" title={auditSummary.path_analyzed}>{auditSummary.path_analyzed}</span>
                </div>
                <div class="flex items-center gap-4">
                  <span>{$t ? $t('audit.files_analyzed') : ''} <strong class="text-primary-700 dark:text-primary-400">{auditSummary.files_scanned}</strong></span>
                  <span>{$t ? $t('audit.files_omitted') : ''} <strong class="text-slate-500">{auditSummary.files_ignored}</strong></span>
                  <span>{$t ? $t('audit.entities_detected') : ''} <strong class="text-amber-600 dark:text-amber-400">{auditSummary.total_entities}</strong></span>
                </div>
              </div>
            {/if}

            {#if detectedItems.length > 0}
              <!-- Barra de Distribución Categórica de Entidades (Estilo GitHub Language Bar) -->
              {#if categoryStats}
                <div class="mb-3 p-3 bg-white dark:bg-brand-surface/80 rounded-xl border border-slate-200 dark:border-white/5 shadow-sm frosted-card">
                  <div class="flex items-center justify-between text-xs mb-2 font-medium flex-wrap gap-2">
                    <span class="text-slate-600 dark:text-slate-400 font-semibold">{$t ? $t('audit.distribution_title') : ''} ({categoryStats.total}):</span>
                    <div class="flex items-center gap-3 text-[11px] font-mono flex-wrap">
                      {#if categoryStats.red.count > 0}
                        <span class="flex items-center gap-1 text-blue-600 dark:text-blue-400 font-medium">
                          <span class="w-2 h-2 rounded-full bg-blue-500"></span> 🌐 {$t ? $t('categories.network') : ''} ({categoryStats.red.count} · {categoryStats.red.pct}%)
                        </span>
                      {/if}
                      {#if categoryStats.identidad.count > 0}
                        <span class="flex items-center gap-1 text-purple-600 dark:text-purple-400 font-medium">
                          <span class="w-2 h-2 rounded-full bg-purple-500"></span> 🪪 {$t ? $t('categories.identity') : ''} ({categoryStats.identidad.count} · {categoryStats.identidad.pct}%)
                        </span>
                      {/if}
                      {#if categoryStats.sistemas.count > 0}
                        <span class="flex items-center gap-1 text-emerald-600 dark:text-emerald-400 font-medium">
                          <span class="w-2 h-2 rounded-full bg-emerald-500"></span> 🖥️ {$t ? $t('categories.systems') : ''} ({categoryStats.sistemas.count} · {categoryStats.sistemas.pct}%)
                        </span>
                      {/if}
                      {#if categoryStats.claves.count > 0}
                        <span class="flex items-center gap-1 text-amber-600 dark:text-amber-400 font-medium">
                          <span class="w-2 h-2 rounded-full bg-amber-500"></span> 💳 {$t ? $t('categories.keys') : ''} ({categoryStats.claves.count} · {categoryStats.claves.pct}%)
                        </span>
                      {/if}
                    </div>
                  </div>
                  <div class="h-2 w-full bg-slate-200 dark:bg-white/10 rounded-full overflow-hidden flex">
                    {#if categoryStats.red.count > 0}
                      <div style="width: {categoryStats.red.pct}%" class="bg-blue-500 transition-all duration-300" title="{$t ? $t('categories.network') : ''}: {categoryStats.red.count} ({categoryStats.red.pct}%)"></div>
                    {/if}
                    {#if categoryStats.identidad.count > 0}
                      <div style="width: {categoryStats.identidad.pct}%" class="bg-purple-500 transition-all duration-300" title="{$t ? $t('categories.identity') : ''}: {categoryStats.identidad.count} ({categoryStats.identidad.pct}%)"></div>
                    {/if}
                    {#if categoryStats.sistemas.count > 0}
                      <div style="width: {categoryStats.sistemas.pct}%" class="bg-emerald-500 transition-all duration-300" title="{$t ? $t('categories.systems') : ''}: {categoryStats.sistemas.count} ({categoryStats.sistemas.pct}%)"></div>
                    {/if}
                    {#if categoryStats.claves.count > 0}
                      <div style="width: {categoryStats.claves.pct}%" class="bg-amber-500 transition-all duration-300" title="{$t ? $t('categories.keys') : ''}: {categoryStats.claves.count} ({categoryStats.claves.pct}%)"></div>
                    {/if}
                  </div>
                </div>
              {/if}

              <!-- Barra de Acciones del Desglose/Escáner -->
              <div class="mb-3 flex flex-wrap items-center justify-between gap-2 p-2 bg-slate-100 dark:bg-slate-900/60 rounded-xl border border-slate-200 dark:border-white/5 text-xs">
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    on:click={() => handleBatchOmitScanItems(true)}
                    class="px-2.5 py-1.5 bg-amber-500/10 hover:bg-amber-500/20 text-amber-700 dark:text-amber-400 font-semibold rounded-lg border border-amber-500/20 transition flex items-center gap-1"
                    title={$t ? $t('audit.omit_tooltip') : ''}
                  >
                    <span>🚫</span> {$t ? $t('audit.omit_btn') : ''} {selectedScanOriginals.length > 0 ? `(${selectedScanOriginals.length})` : ($t ? $t('audit.all_label') : '')}
                  </button>
                  <button
                    type="button"
                    on:click={() => handleBatchOmitScanItems(false)}
                    class="px-2.5 py-1.5 bg-emerald-500/10 hover:bg-emerald-500/20 text-emerald-700 dark:text-emerald-400 font-semibold rounded-lg border border-emerald-500/20 transition flex items-center gap-1"
                    title={$t ? $t('audit.protect_tooltip') : ''}
                  >
                    <span>🛡️</span> {$t ? $t('audit.protect_btn') : ''} {selectedScanOriginals.length > 0 ? `(${selectedScanOriginals.length})` : ($t ? $t('audit.all_label') : '')}
                  </button>
                </div>

                <div class="flex items-center gap-2">
                  {#if auditSummary && auditSummary.path_analyzed}
                    <button
                      type="button"
                      on:click={async () => {
                        const path = auditSummary.path_analyzed;
                        const isDir = await invokeTauri("is_directory", { path });
                        const itemName = path.split(/[/\\]/).filter(Boolean).pop() || path;
                        studioDropModal = {
                          path,
                          name: itemName,
                          isDir,
                          isReverse: false,
                          copyMode: true,
                          suffix: copySuffix,
                          saveSuffixDefault: false,
                          cleanCache: false,
                          exportMarkdown: hasPandoc && exportMarkdown,
                          protectFilename: false,
                          encodedMode: "reencode",
                          mergeChunks: false
                        };
                      }}
                      class="px-3.5 py-1.5 bg-gradient-to-r from-emerald-600 to-emerald-500 hover:from-emerald-500 hover:to-emerald-400 text-white font-bold rounded-lg transition shadow-md flex items-center gap-1.5"
                      title={$t ? $t('audit.protect_file_tooltip') : ''}
                    >
                      <span>🛡️</span> {$t ? $t('audit.protect_file_btn') : ''}
                    </button>
                  {/if}
                  <button
                    type="button"
                    on:click={clearScanResults}
                    class="px-2.5 py-1.5 bg-slate-200 hover:bg-slate-300 dark:bg-white/10 dark:hover:bg-white/20 text-slate-700 dark:text-slate-300 font-semibold rounded-lg transition flex items-center gap-1"
                    title={$t ? $t('audit.clear_results_tooltip') : ''}
                  >
                    <span>🗑️</span> {$t ? $t('audit.clear_results_btn') : ''}
                  </button>
                  <button
                    type="button"
                    on:click={handleSaveScanToVault}
                    class="px-3.5 py-1.5 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-lg transition shadow-md shadow-primary-500/20 flex items-center gap-1.5"
                    title={$t ? $t('audit.save_vault_tooltip') : ''}
                  >
                    <span>💾</span> {$t ? $t('audit.save_vault_btn') : ''} ({detectedItems.length})
                  </button>
                </div>
              </div>
            {/if}

            <div class="flex-1 overflow-auto rounded-xl border border-slate-200 dark:border-white/10 bg-slate-50 dark:bg-slate-950/80 smooth-scroll-tokens">
              <table class="w-full text-left font-mono {editorFontSizeClass}">
                <thead class="bg-slate-200 dark:bg-slate-900/90 text-slate-700 dark:text-slate-400 sticky top-0 border-b border-slate-300 dark:border-white/10">
                  <tr>
                    <th class="p-3 w-12 text-center">
                      <input
                        type="checkbox"
                        checked={visibleDetectedItems.length > 0 && selectedScanOriginals.length === visibleDetectedItems.length}
                        on:change={toggleSelectAllScanItems}
                        class="rounded accent-primary-500 cursor-pointer"
                        title={$t ? $t('audit.toggle_all_tooltip') : ''}
                      />
                    </th>
                    <th class="p-3 w-32">{$t ? $t('audit.col_status') : ''}</th>
                    <th class="p-3 w-40">{$t ? $t('audit.col_type') : ''}</th>
                    <th class="p-3">{$t ? $t('audit.col_original') : ''}</th>
                    <th class="p-3">{$t ? $t('audit.col_protected') : ''}</th>
                    <th class="p-3 w-28 text-center">{$t ? $t('audit.col_action') : ''}</th>
                  </tr>
                </thead>
                <tbody class="divide-y divide-slate-200 dark:divide-white/5 text-slate-700 dark:text-slate-300">
                  {#each visibleDetectedItems as item (item.original)}
                    {@const cat = getDetectorCategory(item.detector_type)}
                    <tr class="hover:bg-black/5 dark:hover:bg-white/5 transition {item.omitted ? 'opacity-50' : ''}">
                      <td class="p-3 text-center">
                        <input
                          type="checkbox"
                          value={item.original}
                          bind:group={selectedScanOriginals}
                          class="rounded accent-primary-500 cursor-pointer"
                        />
                      </td>
                      <td class="p-3">
                        {#if item.omitted || item.pseudonym === '='}
                          <span class="px-2 py-0.5 rounded bg-amber-500/10 text-amber-600 dark:text-amber-400 text-[11px] font-semibold border border-amber-500/20">
                            🚫 {$t ? $t('audit.status_omitted') : ''}
                          </span>
                        {:else}
                          <span class="px-2 py-0.5 rounded bg-emerald-500/10 text-emerald-600 dark:text-emerald-400 text-[11px] font-semibold border border-emerald-500/20">
                            🛡️ {$t ? $t('audit.status_protected') : ''}
                          </span>
                        {/if}
                      </td>
                      <td class="p-3">
                        <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded {cat.bgBadge} {cat.text} text-[11px] font-semibold border {cat.border}">
                          <span>{cat.icon}</span> {getFriendlyDetectorLabel(item.detector_type)}
                        </span>
                      </td>
                      <td class="p-3 text-amber-600 dark:text-amber-300 font-semibold select-text {privacyBlur ? 'privacy-blurred' : ''}">{item.original}</td>
                      <td class="p-3 font-mono select-text {item.omitted ? 'text-slate-400 dark:text-slate-500' : 'text-primary-700 dark:text-primary-400'}">
                        {item.omitted || item.pseudonym === '=' ? '=' : item.pseudonym}
                      </td>
                      <td class="p-3 text-center">
                        <button
                          type="button"
                          on:click={() => toggleSingleScanOmit(item)}
                          class="px-2.5 py-1 rounded-lg text-[11px] font-semibold transition {item.omitted ? 'bg-emerald-500/10 hover:bg-emerald-500/20 text-emerald-600 dark:text-emerald-400 border border-emerald-500/20' : 'bg-amber-500/10 hover:bg-amber-500/20 text-amber-600 dark:text-amber-400 border border-amber-500/20'}"
                        >
                          {item.omitted ? `✓ ${$t ? $t('audit.protect_btn') : ''}` : `🚫 ${$t ? $t('audit.omit_btn') : ''}`}
                        </button>
                      </td>
                    </tr>
                  {:else}
                    <tr>
                      <td colspan="6" class="p-12 text-center text-slate-400 dark:text-slate-500">
                        {#if isScanningDirectory || loading}
                          <div class="text-3xl mb-2 animate-spin inline-block">⏳</div>
                          <div class="font-medium text-primary-600 dark:text-primary-400">{$t ? $t('audit.scanning_in_progress') : ''}</div>
                          <div class="text-xs text-slate-600 dark:text-slate-300 mt-1 max-w-md mx-auto truncate font-mono font-semibold">📄 {scanCurrentFile}</div>
                        {:else}
                          <div class="text-3xl mb-2">🔍</div>
                          <div class="font-medium text-slate-600 dark:text-slate-300">{$t ? $t('audit.no_entities_yet') : ''}</div>
                          <div class="text-xs text-slate-400 mt-1">{$t ? $t('audit.no_entities_hint') : ''}</div>
                        {/if}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </div>
        {/if}
      </div>

    {:else if activeTab === "pairs"}
      <!-- VISTA PARES DE TOKENS -->
      <div in:fade={{ duration: 150 }} class="flex-1 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 p-6 flex flex-col min-h-0 shadow-lg">
        {#if !dismissedTips.pairs}
          <div transition:slide class="mb-4 p-3.5 bg-primary-500/10 border border-primary-500/30 rounded-xl flex items-start justify-between gap-3 text-xs text-slate-700 dark:text-slate-300">
            <div class="flex items-start gap-2.5">
              <span class="text-base">💡</span>
              <div>
                <p class="font-semibold text-slate-900 dark:text-white mb-0.5">{$t ? $t('pairs.tip_title') : ''}</p>
                <p>{$t ? $t('pairs.tip_desc') : ''}</p>
              </div>
            </div>
            <button on:click={() => dismissTip('pairs')} class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-xs px-2 py-0.5 rounded hover:bg-black/5 dark:hover:bg-white/5" title={$t ? $t('studio.dismiss_tip') : ''}>✕</button>
          </div>
        {/if}

        <div class="flex flex-wrap items-center justify-between gap-4 mb-4">
          <div>
            <h2 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
              <span>📑</span> {$t ? $t('pairs.title') : ''} ({filteredPairs.length})
            </h2>
            <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('pairs.subtitle') : ''}</p>
          </div>

          <div class="flex items-center gap-2">
            <!-- Selector de Bóveda -->
            <select
              bind:value={pairsSelectedVault}
              on:change={() => loadPairsForVault(pairsSelectedVault)}
              class="bg-slate-100 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-1.5 text-xs text-slate-800 dark:text-slate-200 font-mono"
            >
              {#each allVaultsList as v}
                <option value={v.path}>{v.name} ({v.size_formatted})</option>
              {/each}
            </select>

            <button
              on:click={() => {
                appConfig.gui.privacy_blur = !appConfig.gui.privacy_blur;
                saveSettings();
              }}
              class="px-2.5 py-1.5 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {privacyBlur ? 'bg-indigo-500/20 border-indigo-500/40 text-indigo-600 dark:text-indigo-400 font-bold' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
              title={privacyBlur ? ($t ? $t('studio.privacy_tooltip_active') : '') : ($t ? $t('studio.privacy_tooltip_inactive') : '')}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>{privacyBlur ? "🙈" : "👁️"}</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{privacyBlur ? ($t ? $t('studio.privacy_active') : '') : ($t ? $t('studio.privacy_inactive') : '')}</span>{/if}
            </button>

            <button
              on:click={openLearningReviewModal}
              class="px-2.5 py-1.5 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold bg-slate-100 hover:bg-slate-200 dark:bg-slate-900/60 dark:hover:bg-white/10 border-slate-200 dark:border-white/10 text-slate-700 dark:text-slate-300"
              title={$t ? $t('pairs.learning_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>🧠</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.learning_btn') : ''} ({detectorLearningStore?.rules?.length || 0})</span>{/if}
            </button>

            <button
              on:click={openAddPairModal}
              class="px-3 py-1.5 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-sm flex items-center gap-1.5"
              title={$t ? $t('pairs.btn_add_pair_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>➕</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.btn_add_pair') : ''}</span>{/if}
            </button>

            {#if selectedPairKeys.length > 0}
              <button
                on:click={() => handleBatchOmitPairs(true)}
                class="px-3 py-1.5 bg-amber-500/20 hover:bg-amber-500/30 text-amber-600 dark:text-amber-400 text-xs font-bold rounded-xl border border-amber-500/30 transition flex items-center gap-1.5"
                title={$t ? $t('pairs.btn_omit_selected_tooltip') : ''}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>🚫</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.btn_omit_selected') : ''} ({selectedPairKeys.length})</span>{/if}
              </button>
              <button
                on:click={() => handleBatchOmitPairs(false)}
                class="px-3 py-1.5 bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-600 dark:text-emerald-400 text-xs font-bold rounded-xl border border-emerald-500/30 transition flex items-center gap-1.5"
                title={$t ? $t('pairs.btn_reactivate_selected_tooltip') : ''}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>✓</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.btn_reactivate_selected') : ''} ({selectedPairKeys.length})</span>{/if}
              </button>
              <button
                on:click={deleteSelectedPairs}
                class="px-3 py-1.5 bg-rose-500/20 hover:bg-rose-500/30 text-rose-600 dark:text-rose-400 text-xs font-bold rounded-xl border border-rose-500/30 transition flex items-center gap-1.5"
                title={$t ? $t('pairs.btn_delete_selected_tooltip') : ''}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>🗑️</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.btn_delete_selected') : ''} ({selectedPairKeys.length})</span>{/if}
              </button>
            {/if}
          </div>
        </div>

        <!-- Filtros y Selección de Pares -->
        <div class="mb-4 flex items-center gap-3">
          <div class="relative flex-1">
            <input
              type="text"
              bind:value={pairSearch}
              placeholder={$t ? $t('pairs.search_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950/60 border border-slate-200 dark:border-white/5 rounded-xl pl-3 pr-8 py-1.5 text-xs text-slate-900 dark:text-white placeholder-slate-400 focus:outline-none focus:ring-1 focus:ring-primary-500"
            />
            {#if pairSearch}
              <button
                type="button"
                on:click={() => (pairSearch = "")}
                class="absolute right-2.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 text-xs w-4 h-4 flex items-center justify-center rounded-full hover:bg-black/5 dark:hover:bg-white/10 transition"
                title={$t ? $t('pairs.clear_filter_tooltip') : ''}
              >
                ✕
              </button>
            {/if}
          </div>
          <div class="flex items-center gap-1 bg-slate-100 dark:bg-white/5 p-0.5 rounded-xl border border-slate-200 dark:border-white/10 shrink-0">
            <button
              type="button"
              on:click={() => (pairVisibilityFilter = "all")}
              class="px-2.5 py-1 text-xs rounded-lg font-semibold transition {pairVisibilityFilter === 'all' ? 'bg-white dark:bg-slate-800 text-slate-900 dark:text-white shadow-sm' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
            >
              {$t ? $t('pairs.filter_all') : 'Todos'}
            </button>
            <button
              type="button"
              on:click={() => (pairVisibilityFilter = "protected")}
              class="px-2.5 py-1 text-xs rounded-lg font-semibold transition {pairVisibilityFilter === 'protected' ? 'bg-white dark:bg-slate-800 text-primary-600 dark:text-primary-400 shadow-sm' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
            >
              {$t ? $t('pairs.filter_protected') : 'Protegidos'}
            </button>
            <button
              type="button"
              on:click={() => (pairVisibilityFilter = "ignored")}
              class="px-2.5 py-1 text-xs rounded-lg font-semibold transition {pairVisibilityFilter === 'ignored' ? 'bg-white dark:bg-slate-800 text-rose-600 dark:text-rose-400 shadow-sm' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
            >
              {$t ? $t('pairs.filter_ignored') : 'Ignorados'}
            </button>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              on:click={() => {
                selectedPairKeys = filteredPairs.map(p => p.original);
              }}
              disabled={filteredPairs.length === 0 || selectedPairKeys.length === filteredPairs.length}
              class="px-2.5 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs rounded-xl border border-slate-300 dark:border-white/10 font-semibold transition flex items-center gap-1 disabled:opacity-40 disabled:cursor-not-allowed"
              title={$t ? $t('pairs.select_all_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>☑️</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.select_all') : ''}</span>{/if}
            </button>
            <button
              type="button"
              on:click={() => {
                selectedPairKeys = [];
              }}
              disabled={selectedPairKeys.length === 0}
              class="px-2.5 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs rounded-xl border border-slate-300 dark:border-white/10 font-semibold transition flex items-center gap-1 disabled:opacity-40 disabled:cursor-not-allowed"
              title={$t ? $t('pairs.deselect_all_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>⬜</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('pairs.deselect_all') : ''}</span>{/if}
            </button>
          </div>
        </div>

        <!-- Tabla de Pares -->
        <div class="flex-1 overflow-auto rounded-xl border border-slate-200 dark:border-white/10 bg-slate-50 dark:bg-slate-950/80 smooth-scroll-tokens">
          <table class="w-full text-left text-xs font-mono">
            <thead class="bg-slate-200 dark:bg-slate-900 text-slate-700 dark:text-slate-400 sticky top-0 z-10 border-b border-slate-300 dark:border-white/10">
              <tr>
                <th class="p-3 w-12 text-center">{$t ? $t('pairs.col_sel') : ''}</th>
                <th
                  class="p-3 w-40 select-none"
                  aria-sort={pairSortKey === 'type' ? (pairSortDir === 'asc' ? 'ascending' : 'descending') : 'none'}
                >
                  <button
                    type="button"
                    on:click={() => togglePairSort('type')}
                    class="inline-flex items-center gap-1 hover:text-slate-900 dark:hover:text-white focus:outline-none focus:ring-2 focus:ring-primary-500 rounded transition"
                  >
                    {$t ? $t('pairs.col_type') : ''}
                    {#if pairSortKey === 'type'}<span class="text-[10px]" aria-hidden="true">{pairSortDir === 'asc' ? '▲' : '▼'}</span>{/if}
                  </button>
                </th>
                <th
                  class="p-3 select-none"
                  aria-sort={pairSortKey === 'original' ? (pairSortDir === 'asc' ? 'ascending' : 'descending') : 'none'}
                >
                  <button
                    type="button"
                    on:click={() => togglePairSort('original')}
                    class="inline-flex items-center gap-1 hover:text-slate-900 dark:hover:text-white focus:outline-none focus:ring-2 focus:ring-primary-500 rounded transition"
                  >
                    {$t ? $t('pairs.col_original') : ''}
                    {#if pairSortKey === 'original'}<span class="text-[10px]" aria-hidden="true">{pairSortDir === 'asc' ? '▲' : '▼'}</span>{/if}
                  </button>
                </th>
                <th
                  class="p-3 select-none"
                  aria-sort={pairSortKey === 'protected' ? (pairSortDir === 'asc' ? 'ascending' : 'descending') : 'none'}
                >
                  <button
                    type="button"
                    on:click={() => togglePairSort('protected')}
                    class="inline-flex items-center gap-1 hover:text-slate-900 dark:hover:text-white focus:outline-none focus:ring-2 focus:ring-primary-500 rounded transition"
                  >
                    {$t ? $t('pairs.col_protected') : ''}
                    {#if pairSortKey === 'protected'}<span class="text-[10px]" aria-hidden="true">{pairSortDir === 'asc' ? '▲' : '▼'}</span>{/if}
                  </button>
                </th>
                <th class="p-3 w-36 text-center">{$t ? $t('pairs.col_actions') : ''}</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-200 dark:divide-white/5 text-slate-700 dark:text-slate-300">
              {#each visiblePairs as item (item.original)}
                <tr class="hover:bg-black/5 dark:hover:bg-white/5 transition {item.omitted || item.pseudonym === '=' ? 'opacity-80 bg-amber-500/5' : ''}">
                  <td class="p-3 text-center">
                    <input
                      type="checkbox"
                      checked={selectedPairKeysSet.has(item.original)}
                      on:change={(e) => {
                        if (e.target.checked) {
                          selectedPairKeys = [...selectedPairKeys, item.original];
                        } else {
                          selectedPairKeys = selectedPairKeys.filter(k => k !== item.original);
                        }
                      }}
                      class="rounded accent-primary-500 cursor-pointer"
                    />
                  </td>
                  <td class="p-3">
                    {#if item.omitted || item.pseudonym === "="}
                      <span class="px-2 py-0.5 rounded bg-rose-500/10 text-rose-600 dark:text-rose-400 text-[11px] border border-rose-500/20 font-bold">
                        🚫 {$t ? $t('pairs.status_ignored') : ''}
                      </span>
                    {:else}
                      <span class="px-2 py-0.5 rounded bg-primary-500/10 text-primary-700 dark:text-primary-400 text-[11px] border border-primary-500/20">
                        {getFriendlyDetectorLabel(item.detector_type)}
                      </span>
                    {/if}
                  </td>
                  <td class="p-3 text-amber-600 dark:text-amber-300 font-semibold select-text {privacyBlur ? 'privacy-blurred' : ''}">{item.original}</td>
                  <td class="p-3 text-primary-700 dark:text-primary-400 select-text">
                    {#if editingPairOriginal === item.original}
                      <div class="flex items-center gap-1">
                        <input
                          type="text"
                          bind:value={editingPairPseudo}
                          class="bg-white dark:bg-slate-900 border border-primary-500 rounded px-2 py-0.5 text-xs text-primary-600 dark:text-primary-400 font-mono w-48"
                        />
                        <button on:click={() => saveInlineEditPair(item)} class="text-xs px-2 py-0.5 bg-primary-600 text-slate-950 font-bold rounded">✓</button>
                        <button on:click={() => (editingPairOriginal = null)} class="text-xs px-2 py-0.5 bg-slate-300 dark:bg-white/10 rounded">✕</button>
                      </div>
                    {:else if item.omitted || item.pseudonym === "="}
                      <span class="text-slate-400 italic">{$t ? $t('pairs.omitted_note') : ''}</span>
                    {:else}
                      <span>{item.pseudonym}</span>
                    {/if}
                  </td>
                  <td class="p-3 text-center">
                    <div class="flex items-center justify-center gap-2">
                      <button
                        on:click={() => handleToggleOmitPair(item)}
                        class="p-1 transition font-bold {item.omitted || item.pseudonym === '=' ? 'text-emerald-500 hover:text-emerald-700' : 'text-amber-500 hover:text-amber-700'}"
                        title={item.omitted || item.pseudonym === '=' ? ($t ? $t('pairs.btn_reactivate_selected_tooltip') : '') : ($t ? $t('pairs.btn_omit_selected_tooltip') : '')}
                      >
                        {item.omitted || item.pseudonym === '=' ? `✓ ${$t ? $t('pairs.btn_reactivate_selected') : ''}` : `🚫 ${$t ? $t('pairs.btn_ignore') : ''}`}
                      </button>
                      <button
                        on:click={() => startInlineEditPair(item)}
                        class="p-1 text-slate-500 hover:text-slate-800 dark:hover:text-white transition"
                        title={$t ? $t('pairs.edit_tooltip') : ''}
                      >
                        ✏️
                      </button>
                      <button
                        on:click={() => deleteSinglePair(item.original)}
                        class="p-1 text-rose-500 hover:text-rose-700 transition"
                        title={$t ? $t('pairs.delete_tooltip') : ''}
                      >
                        🗑️
                      </button>
                    </div>
                  </td>
                </tr>
              {:else}
                <tr>
                  <td colspan="5" class="p-12 text-center text-slate-400 dark:text-slate-500">
                    <div class="text-3xl mb-2">📑</div>
                    <div class="font-medium text-slate-600 dark:text-slate-300">{$t ? $t('pairs.no_pairs') : ''}</div>
                  </td>
                </tr>
              {/each}
              {#if visiblePairs.length < filteredPairs.length}
                <tr use:observePairsLoadMore>
                  <td colspan="5" class="p-3 text-center text-xs text-slate-500 dark:text-slate-400 bg-slate-50/60 dark:bg-slate-900/40">
                    <span>{visiblePairs.length} / {filteredPairs.length}</span>
                    <button
                      type="button"
                      on:click={loadMorePairsChunk}
                      class="ml-3 px-2.5 py-1 rounded-lg bg-primary-500/15 text-primary-700 dark:text-primary-300 font-semibold hover:bg-primary-500/25 transition"
                    >
                      + {Math.min(PAIRS_CHUNK_SIZE, filteredPairs.length - visiblePairs.length)}
                    </button>
                  </td>
                </tr>
              {/if}
            </tbody>
          </table>
        </div>
      </div>

    {:else if activeTab === "vaults"}
      <!-- VISTA GESTOR DE BÓVEDAS Y BACKUPS -->
      <div in:fade={{ duration: 150 }} class="flex-1 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 p-6 flex flex-col min-h-0 shadow-lg">
        {#if !dismissedTips.vaults}
          <div transition:slide class="mb-4 p-3.5 bg-primary-500/10 border border-primary-500/30 rounded-xl flex items-start justify-between gap-3 text-xs text-slate-700 dark:text-slate-300">
            <div class="flex items-start gap-2.5">
              <span class="text-base">💡</span>
              <div>
                <p class="font-semibold text-slate-900 dark:text-white mb-0.5">{$t ? $t('vaults.tip_title') : ''}</p>
                <p>{$t ? $t('vaults.tip_desc') : ''}</p>
              </div>
            </div>
            <button on:click={() => dismissTip('vaults')} class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-xs px-2 py-0.5 rounded hover:bg-black/5 dark:hover:bg-white/5" title={$t ? $t('studio.dismiss_tip') : ''}>✕</button>
          </div>
        {/if}

        <div class="flex flex-wrap items-center justify-between gap-4 mb-4">
          <div>
            <h2 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
              <span>🗄️</span> {$t ? $t('vaults.title') : ''}
            </h2>
            <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('vaults.subtitle') : ''}</p>
          </div>

          <div class="flex items-center gap-2">
            <button
              on:click={() => openHelp('password_why')}
              class="px-2.5 py-1.5 text-xs font-semibold rounded-xl bg-amber-500/10 hover:bg-amber-500/20 text-amber-600 dark:text-amber-400 border border-amber-500/30 flex items-center gap-1.5 transition"
              title={$t ? $t('vaults.why_password_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>🔐</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('vaults.why_password_btn') : ''}</span>{/if}
            </button>
            <button
              on:click={() => (showCreateVaultModal = true)}
              class="px-3 py-1.5 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-sm flex items-center gap-1.5"
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>➕</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('vaults.btn_new') : ''}</span>{/if}
            </button>
            <button
              on:click={handleImportVault}
              class="px-3 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs font-semibold rounded-xl border border-slate-300 dark:border-white/10 transition flex items-center gap-1.5"
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>📥</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('vaults.btn_import') : ''}</span>{/if}
            </button>
            <button
              on:click={() => (showBackupModal = true)}
              class="px-3 py-1.5 bg-amber-500/10 hover:bg-amber-500/20 text-amber-600 dark:text-amber-400 text-xs font-semibold rounded-xl border border-amber-500/30 transition flex items-center gap-1.5"
              title={$t ? $t('vaults.btn_backup_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>📦</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('vaults.btn_backup') : ''}</span>{/if}
            </button>
            <button
              on:click={handleRestoreBackup}
              class="px-3 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs font-semibold rounded-xl border border-slate-300 dark:border-white/10 transition flex items-center gap-1.5"
              title={$t ? $t('vaults.btn_restore_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>♻️</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('vaults.btn_restore') : ''}</span>{/if}
            </button>
          </div>
        </div>

        <!-- Lista / Grid de Bóvedas -->
        <div class="flex-1 overflow-auto rounded-xl border border-slate-200 dark:border-white/10 bg-slate-50 dark:bg-slate-950/80">
          <table class="w-full text-left text-xs font-mono">
            <thead class="bg-slate-200 dark:bg-slate-900/90 text-slate-700 dark:text-slate-400 sticky top-0 border-b border-slate-300 dark:border-white/10">
              <tr>
                <th class="p-3">{$t ? $t('vaults.col_filename') : ''}</th>
                <th class="p-3 w-28">{$t ? $t('vaults.col_size') : ''}</th>
                <th class="p-3 w-32">{$t ? $t('vaults.col_status') : ''}</th>
                <th class="p-3">{$t ? $t('vaults.col_path') : ''}</th>
                <th class="p-3 w-48 text-center">{$t ? $t('vaults.col_actions') : ''}</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-200 dark:divide-white/5 text-slate-700 dark:text-slate-300">
              {#each allVaultsList as vault}
                <tr
                  on:dblclick={() => { if (vault.path !== vaultPath) checkAndLoadVault(vault.path, null); }}
                  class="hover:bg-black/5 dark:hover:bg-white/5 transition cursor-pointer {vault.path === vaultPath ? 'bg-primary-500/5 font-semibold' : ''}"
                  title={vault.path === vaultPath ? ($t ? $t('vaults.active_vault') : '') : ($t ? $t('vaults.dblclick_activate_tooltip') : '')}
                >
                  <td class="p-3 text-slate-900 dark:text-white flex items-center gap-2">
                    <span>{vault.path === vaultPath ? '⭐' : '📁'}</span>
                    <span>{vault.name}</span>
                  </td>
                  <td class="p-3 text-slate-500">{vault.size_formatted}</td>
                  <td class="p-3">
                    <span class="px-2 py-0.5 rounded text-[11px] border {vault.is_encrypted ? 'bg-amber-500/10 border-amber-500/30 text-amber-600 dark:text-amber-400' : 'bg-slate-200 dark:bg-white/5 border-slate-300 dark:border-white/10 text-slate-600 dark:text-slate-400'}">
                      {vault.is_encrypted ? `🔒 ${$t ? $t('vaults.status_encrypted') : ''}` : `🔓 ${$t ? $t('vaults.status_plain') : ''}`}
                    </span>
                  </td>
                  <td class="p-3 text-slate-500 truncate max-w-xs" title={vault.path}>{vault.path}</td>
                  <td class="p-3 text-center">
                    <div class="flex items-center justify-center gap-2">
                      {#if vault.path === vaultPath}
                        <span class="px-2.5 py-0.5 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400 rounded border border-emerald-500/30 text-[11px] font-bold flex items-center gap-1 shadow-sm">
                          ⭐ {$t ? $t('vaults.badge_active') : ''}
                        </span>
                      {:else}
                        <button
                          on:click={() => checkAndLoadVault(vault.path, null)}
                          class="px-2 py-0.5 bg-primary-600/10 hover:bg-primary-600/20 text-primary-700 dark:text-primary-400 rounded border border-primary-500/20 text-[11px] font-bold transition"
                          title={$t ? $t('vaults.activate_tooltip') : ''}
                        >
                          {$t ? $t('vaults.btn_activate') : ''}
                        </button>
                      {/if}
                      {#if vault.has_backup}
                        <button
                          on:click={() => handleRestoreVaultBak(vault.name)}
                          class="px-2 py-0.5 bg-amber-500/10 hover:bg-amber-500/20 text-amber-600 dark:text-amber-400 rounded border border-amber-500/30 text-[11px] font-bold"
                          title={$t ? $t('vaults.restore_bak_tooltip') : ''}
                        >
                          ↺ .bak
                        </button>
                      {/if}
                      <button
                        on:click={() => openVaultPasswordModal(vault)}
                        class="p-1 text-amber-600 dark:text-amber-400 hover:text-amber-700 dark:hover:text-amber-300"
                        title={vault.is_encrypted ? ($t ? $t('vaults.change_password_tooltip') : '') : ($t ? $t('vaults.set_password_tooltip') : '')}
                      >
                        🔑
                      </button>
                      <button
                        on:click={() => openRenameVault(vault)}
                        class="p-1 text-slate-500 hover:text-slate-800 dark:hover:text-white"
                        title={$t ? $t('vaults.rename_tooltip') : ''}
                      >
                        ✏️
                      </button>
                      <button
                        on:click={() => handleExportVault(vault)}
                        class="p-1 text-slate-500 hover:text-slate-800 dark:hover:text-white"
                        title={$t ? $t('vaults.export_tooltip') : ''}
                      >
                        📤
                      </button>
                      <button
                        on:click={() => handleDeleteVault(vault)}
                        class="p-1 text-rose-500 hover:text-rose-700"
                        title={$t ? $t('vaults.delete_tooltip') : ''}
                      >
                        🗑️
                      </button>
                    </div>
                  </td>
                </tr>
              {:else}
                <tr>
                  <td colspan="5" class="p-12 text-center text-slate-400 dark:text-slate-500">
                    <div class="text-3xl mb-2">🗄️</div>
                    <div class="font-medium text-slate-600 dark:text-slate-300">{$t ? $t('vaults.empty') : ''}</div>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>

    {:else if activeTab === "watch"}
      <!-- VISTA PORTAPAPELES (WATCH) -->
      <div in:fade={{ duration: 150 }} class="flex-1 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 p-6 flex flex-col shadow-lg overflow-auto">
        <div>
          {#if !dismissedTips.watch}
            <div transition:slide class="mb-4 p-3.5 bg-primary-500/10 border border-primary-500/30 rounded-xl flex items-start justify-between gap-3 text-xs text-slate-700 dark:text-slate-300">
              <div class="flex items-start gap-2.5">
                <span class="text-base">💡</span>
                <div>
                  <p class="font-semibold text-slate-900 dark:text-white mb-0.5">{$t ? $t('watch.tip_title') : ''}</p>
                  <p>{$t ? $t('watch.tip_desc') : ''}</p>
                </div>
              </div>
              <button on:click={() => dismissTip('watch')} class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-xs px-2 py-0.5 rounded hover:bg-black/5 dark:hover:bg-white/5" title={$t ? $t('studio.dismiss_tip') : ''}>✕</button>
            </div>
          {/if}

          <div class="flex items-center justify-between pb-4 border-b border-slate-200 dark:border-white/10 mb-6">
            <div>
              <h2 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>📋</span> {$t ? $t('watch.title') : ''}
              </h2>
              <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5">{$t ? $t('watch.subtitle') : ''}</p>
            </div>
            
            <div class="flex items-center gap-2">
              <button
                type="button"
                on:click={toggleWatchMode}
                class="px-3.5 py-1.5 rounded-xl text-xs font-bold transition flex items-center gap-1.5 shadow-sm {isWatching ? 'bg-rose-600 hover:bg-rose-500 text-white shadow-rose-500/20' : 'bg-primary-600 hover:bg-primary-500 text-slate-950 shadow-primary-500/20'}"
                title={isWatching ? ($t ? $t('watch.btn_stop') : '') : ($t ? $t('watch.btn_start') : '')}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>{isWatching ? '⏹️' : '▶️'}</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{isWatching ? ($t ? $t('watch.btn_stop') : '') : ($t ? $t('watch.btn_start') : '')}</span>{/if}
              </button>

              <button
                type="button"
                on:click={() => {
                  appConfig.gui.privacy_blur = !appConfig.gui.privacy_blur;
                  saveSettings();
                }}
                class="px-3 py-1.5 rounded-xl text-xs flex items-center justify-center gap-1.5 transition border font-semibold {privacyBlur ? 'bg-indigo-500/20 border-indigo-500/40 text-indigo-600 dark:text-indigo-400 font-bold' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
                title={privacyBlur ? ($t ? $t('studio.privacy_tooltip_active') : '') : ($t ? $t('studio.privacy_tooltip_inactive') : '')}
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>{privacyBlur ? "🙈" : "👁️"}</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{privacyBlur ? ($t ? $t('studio.privacy_active') : '') : ($t ? $t('studio.privacy_inactive') : '')}</span>{/if}
              </button>

              <button
                on:click={handleClearClipboard}
                class="px-3.5 py-1.5 bg-rose-500/10 hover:bg-rose-500/20 text-rose-600 dark:text-rose-400 rounded-xl border border-rose-500/30 text-xs font-bold transition flex items-center gap-1.5 shadow-sm"
              >
                {#if toolbarButtonStyle !== 'text_only'}<span>🧹</span>{/if}
                {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('watch.btn_clear_clip') : ''}</span>{/if}
              </button>
            </div>
          </div>

          {#if clipboardError}
            <div class="mb-4 p-3.5 bg-amber-500/10 border border-amber-500/30 rounded-xl flex items-start gap-3 text-xs text-amber-800 dark:text-amber-200">
              <span class="text-base">⚠️</span>
              <div class="flex-1">
                <p class="font-bold text-slate-900 dark:text-white mb-0.5">{$t ? $t('watch.linux_warn_title') : ''}</p>
                <p class="mb-1">{clipboardError}</p>
                <p class="text-[11px] text-slate-500 dark:text-slate-400">{$t ? $t('watch.linux_warn_desc') : ''}</p>
              </div>
            </div>
          {/if}

          <div class="grid grid-cols-1 md:grid-cols-2 gap-6 mb-6">
            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-3">
              <div class="flex items-center justify-between">
                <span class="text-xs font-bold uppercase tracking-wider text-slate-600 dark:text-slate-400">{$t ? $t('watch.direction_title') : ''}</span>
                <span class="text-[10px] font-mono px-2 py-0.5 rounded-full {watchDirection === 'obfuscate' ? 'bg-primary-500/10 text-primary-600 dark:text-primary-400 border border-primary-500/20' : 'bg-indigo-500/10 text-indigo-600 dark:text-indigo-400 border border-indigo-500/20'}">
                  {watchDirection === 'obfuscate' ? ($t ? $t('watch.mode_protect') : '') : ($t ? $t('watch.mode_restore') : '')}
                </span>
              </div>
              
              <!-- Selector de Tarjetas Táctiles Interactivas -->
              <div class="grid grid-cols-2 gap-3">
                <!-- Tarjeta: Proteger -->
                <button
                  type="button"
                  on:click={() => {
                    watchDirection = 'obfuscate';
                    if (isWatching) {
                      statusMessage = tr("status.watch_started_protect");
                    }
                  }}
                  class="p-3 rounded-xl border text-left transition duration-150 flex flex-col justify-between gap-2 cursor-pointer {watchDirection === 'obfuscate' ? 'bg-primary-500/15 border-primary-500/50 shadow-md ring-2 ring-primary-500/20 text-slate-900 dark:text-white' : 'bg-white/80 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 hover:border-slate-300 dark:hover:border-white/20 text-slate-600 dark:text-slate-400'}"
                  title={$t ? $t('watch.protect_card_tooltip') : ''}
                >
                  <div class="flex items-center justify-between gap-1">
                    {#if toolbarButtonStyle !== 'text_only'}
                      <div class="flex items-center gap-1 text-base font-bold text-primary-600 dark:text-primary-400">
                        <span>🛡️</span>
                        <span class="text-xs">➔</span>
                      </div>
                    {/if}
                    <span class="w-2.5 h-2.5 rounded-full {watchDirection === 'obfuscate' ? 'bg-primary-500 ring-2 ring-primary-500/40' : 'bg-slate-300 dark:bg-white/10'}"></span>
                  </div>

                  <div>
                    {#if toolbarButtonStyle !== 'icons_only'}
                      <p class="text-xs font-bold leading-tight">{$t ? $t('studio.btn_anonymize') : ''}</p>
                    {/if}
                    <p class="text-[10px] font-mono mt-0.5 text-slate-500 dark:text-slate-400">
                      {$t ? $t('watch.flow_orig_to_prot') : ''}
                    </p>
                  </div>
                </button>

                <!-- Tarjeta: Restaurar -->
                <button
                  type="button"
                  on:click={() => {
                    watchDirection = 'deobfuscate';
                    if (isWatching) {
                      statusMessage = tr("status.watch_started_restore");
                    }
                  }}
                  class="p-3 rounded-xl border text-left transition duration-150 flex flex-col justify-between gap-2 cursor-pointer {watchDirection === 'deobfuscate' ? 'bg-indigo-500/15 border-indigo-500/50 shadow-md ring-2 ring-indigo-500/20 text-slate-900 dark:text-white' : 'bg-white/80 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 hover:border-slate-300 dark:hover:border-white/20 text-slate-600 dark:text-slate-400'}"
                  title={$t ? $t('watch.restore_card_tooltip') : ''}
                >
                  <div class="flex items-center justify-between gap-1">
                    {#if toolbarButtonStyle !== 'text_only'}
                      <div class="flex items-center gap-1 text-base font-bold text-indigo-600 dark:text-indigo-400">
                        <span class="text-xs">⮜</span>
                        <span>🔄</span>
                      </div>
                    {/if}
                    <span class="w-2.5 h-2.5 rounded-full {watchDirection === 'deobfuscate' ? 'bg-indigo-500 ring-2 ring-indigo-500/40' : 'bg-slate-300 dark:bg-white/10'}"></span>
                  </div>

                  <div>
                    {#if toolbarButtonStyle !== 'icons_only'}
                      <p class="text-xs font-bold leading-tight">{$t ? $t('studio.btn_deanonymize') : ''}</p>
                    {/if}
                    <p class="text-[10px] font-mono mt-0.5 text-slate-500 dark:text-slate-400">
                      {$t ? $t('watch.flow_prot_to_orig') : ''}
                    </p>
                  </div>
                </button>
              </div>
            </div>

            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-3">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-600 dark:text-slate-400">{$t ? $t('watch.listen_status_title') : ''}</span>
              <div class="flex items-center gap-2">
                <span class="w-3 h-3 rounded-full {isWatching ? 'bg-emerald-500 animate-pulse' : 'bg-slate-400'}"></span>
                <span class="text-xs font-semibold text-slate-800 dark:text-slate-200">
                  {isWatching ? ($t ? $t('watch.status_active') : '') : ($t ? $t('watch.status_inactive') : '')}
                </span>
              </div>
              <p class="text-[11px] text-slate-400">{$t ? $t('vaults.active_vault') : ''}: <span class="font-mono text-primary-500">{vaultPath || 'default.lexi'}</span></p>
            </div>
          </div>

          <!-- Inspector de Tokens en Vivo -->
          <div class="mt-4 flex-1 flex flex-col min-h-0">
            <div class="flex items-center justify-between mb-2">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300 flex items-center gap-1.5">
                <span>🔍</span> {$t ? $t('watch.live_inspector_title') : ''}
                {#if clipboardEvents.length > 0}
                  <span class="px-2 py-0.5 rounded-full bg-primary-500/10 text-primary-600 dark:text-primary-400 text-[10px] font-mono border border-primary-500/20">
                    {clipboardEvents.length} {$t ? $t('watch.events_unit') : ''}
                  </span>
                {/if}
              </span>

              {#if clipboardEvents.length > 0}
                <button
                  on:click={() => (clipboardEvents = [])}
                  class="text-[11px] text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 transition"
                >
                  {$t ? $t('watch.clear_history') : ''}
                </button>
              {/if}
            </div>

            <div class="overflow-auto rounded-xl border border-slate-200 dark:border-white/10 bg-slate-50 dark:bg-slate-950/80 p-3 space-y-2.5 max-h-64 min-h-[160px] smooth-scroll-tokens">
              {#each clipboardEvents as ev (ev.id)}
                <div class="p-3 bg-white dark:bg-slate-900/90 rounded-xl border border-slate-200 dark:border-white/5 shadow-sm space-y-2">
                  <div class="flex items-center justify-between text-xs">
                    <div class="flex items-center gap-2 font-mono">
                      <span class="text-slate-400 text-[11px]">{ev.timestamp}</span>
                      <span class="px-2 py-0.5 rounded text-[10px] font-bold uppercase {ev.direction === 'obfuscate' ? 'bg-primary-500/10 text-primary-600 dark:text-primary-400 border border-primary-500/20' : 'bg-indigo-500/10 text-indigo-600 dark:text-indigo-400 border border-indigo-500/20'}">
                        {ev.direction === 'obfuscate' ? ($t ? $t('watch.badge_protection') : '') : ($t ? $t('watch.badge_restoration') : '')}
                      </span>
                    </div>
                    <span class="text-[11px] font-medium text-slate-500">{ev.tokens.length} {$t ? $t('watch.entities_recognized') : ''}</span>
                  </div>

                  <div class="grid grid-cols-1 md:grid-cols-2 gap-2 text-xs font-mono pt-1">
                    <div class="p-2 rounded bg-slate-100 dark:bg-slate-950/80 border border-slate-200 dark:border-white/5">
                      <span class="block text-[10px] text-slate-400 font-sans uppercase font-bold mb-1">{$t ? $t('watch.captured_text') : ''}</span>
                      {#if showTokenBadges}
                        <p class="truncate text-slate-700 dark:text-slate-300 select-all {privacyBlur ? 'privacy-blurred' : ''}" title={ev.originalText}>
                          {@html renderHighlightedTokens(ev.originalText, ev.direction === 'deobfuscate', ev.tokens)}
                        </p>
                      {:else}
                        <p class="truncate text-slate-700 dark:text-slate-300 select-all {privacyBlur ? 'privacy-blurred' : ''}" title={ev.originalText}>{ev.originalText}</p>
                      {/if}
                    </div>
                    <div class="p-2 rounded bg-slate-100 dark:bg-slate-950/80 border border-slate-200 dark:border-white/5">
                      <span class="block text-[10px] text-primary-500 font-sans uppercase font-bold mb-1">{$t ? $t('watch.clipboard_result') : ''}</span>
                      {#if showTokenBadges}
                        <p class="truncate text-primary-700 dark:text-primary-300 select-all" title={ev.transformedText}>
                          {@html renderHighlightedTokens(ev.transformedText, ev.direction === 'obfuscate', ev.tokens)}
                        </p>
                      {:else}
                        <p class="truncate text-primary-700 dark:text-primary-300 select-all" title={ev.transformedText}>{ev.transformedText}</p>
                      {/if}
                    </div>
                  </div>

                  {#if showTokenBadges}
                    {#if ev.tokens.length > 0}
                      <div class="flex flex-wrap gap-1.5 pt-1">
                        {#each ev.tokens as tok}
                          <div class="inline-flex items-center gap-1.5 px-2 py-1 bg-slate-100 dark:bg-slate-800/80 border border-slate-200 dark:border-white/10 rounded-lg text-xs font-mono">
                            <span class="text-[10px] px-1 py-0.2 bg-primary-500/20 text-primary-600 dark:text-primary-300 rounded font-semibold">{getFriendlyDetectorLabel(tok.detector_type)}</span>
                            <span class="text-amber-600 dark:text-amber-400 font-semibold {privacyBlur ? 'privacy-blurred' : ''}">{tok.original}</span>
                            <span class="text-slate-400">→</span>
                            <span class="text-primary-600 dark:text-primary-400">{tok.pseudonym}</span>
                          </div>
                        {/each}
                      </div>
                    {:else}
                      <p class="text-[11px] text-slate-400 italic">{$t ? $t('watch.zero_tokens_note') : ''}</p>
                    {/if}
                  {/if}
                </div>
              {:else}
                <div class="h-full flex flex-col items-center justify-center py-8 text-slate-400 dark:text-slate-500 text-center">
                  <div class="text-3xl mb-2">📋</div>
                  <p class="text-xs font-medium">{$t ? $t('watch.waiting_activity') : ''}</p>
                  <p class="text-[11px] text-slate-400 mt-0.5">{$t ? $t('watch.waiting_hint') : ''}</p>
                </div>
              {/each}
            </div>
          </div>
        </div>
      </div>

    {:else if activeTab === "config"}
      <!-- VISTA CONFIGURACIÓN -->
      <div in:fade={{ duration: 150 }} class="flex-1 flex flex-col gap-4 min-h-0">
        <!-- SMARTBAR TIER 2 (OPCIONES) -->
        <div class="bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 px-4 py-2.5 flex items-center justify-between gap-3 shadow-sm text-xs flex-wrap shrink-0">
          <div class="flex items-center gap-2.5">
            <span class="font-bold text-slate-900 dark:text-white flex items-center gap-1.5 text-sm">
              <span>⚙️</span> {$t ? $t('config.title') : ''}
            </span>
            <span class="hidden sm:inline-block text-slate-300 dark:text-white/10">|</span>
            <span class="hidden sm:inline-block text-[11px] text-slate-500 dark:text-slate-400">
              {$t ? $t('config.file_label') : ''} <code class="font-mono text-primary-600 dark:text-primary-400">~/.lexishield/config.toml</code>
            </span>
          </div>

          <div class="flex items-center gap-2 flex-wrap">
            <!-- Conmutador Depuración -->
            <button
              type="button"
              on:click={async () => {
                try {
                  debugMode = await invokeTauri("set_debug_mode_command", { enabled: !debugMode });
                  statusMessage = debugMode ? tr("status.debug_enabled") : tr("status.debug_disabled");
                  if (debugMode) fetchDebugLogs();
                } catch (e) {
                  statusMessage = `${tr("common.error")}: ${e}`;
                }
              }}
              class="px-2.5 py-1.5 rounded-xl border text-xs font-semibold transition flex items-center gap-1.5 {debugMode ? 'bg-amber-500/20 border-amber-500/40 text-amber-600 dark:text-amber-400' : 'bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-600 dark:text-slate-300 hover:bg-slate-200 dark:hover:bg-white/10'}"
              title={$t ? $t('config.debug_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>{debugMode ? '🐞' : '⚙️'}</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{debugMode ? ($t ? $t('config.debug_active') : '') : ($t ? $t('config.debug_inactive') : '')}</span>{/if}
            </button>

            <!-- Botón Ver Registro de Logs -->
            <button
              type="button"
              on:click={openLogsModal}
              class="px-2.5 py-1.5 rounded-xl border text-xs font-semibold bg-slate-100 dark:bg-slate-900/60 border-slate-200 dark:border-white/10 text-slate-700 dark:text-slate-300 hover:bg-slate-200 dark:hover:bg-white/10 transition flex items-center gap-1.5"
              title={$t ? $t('config.btn_view_logs_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>📋</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('config.btn_view_logs') : ''}</span>{/if}
            </button>

            <!-- Botón Restablecer -->
            <button
              type="button"
              on:click={async () => {
                if (await askConfirm(tr("status.config_reset_confirm"))) {
                  await invokeTauri("reset_config_command");
                  await loadSettings();
                  statusMessage = tr("status.config_reset_ok");
                }
              }}
              class="px-2.5 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-slate-900/60 dark:hover:bg-white/10 text-slate-600 dark:text-slate-300 text-xs font-semibold rounded-xl border border-slate-200 dark:border-white/10 transition flex items-center gap-1.5"
              title={$t ? $t('config.btn_reset_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>🔄</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('config.btn_reset') : ''}</span>{/if}
            </button>

            <!-- Botón Guardar Configuración (Principal) -->
            <button
              type="button"
              on:click={saveSettings}
              class="px-3.5 py-1.5 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-sm flex items-center gap-1.5"
              title={$t ? $t('config.btn_save_tooltip') : ''}
            >
              {#if toolbarButtonStyle !== 'text_only'}<span>💾</span>{/if}
              {#if toolbarButtonStyle !== 'icons_only'}<span>{$t ? $t('config.btn_save') : ''}</span>{/if}
            </button>
          </div>
        </div>

        <!-- PANEL DE BLOQUES DE CONFIGURACIÓN -->
        <div class="flex-1 bg-white dark:bg-brand-surface/80 backdrop-blur-md rounded-2xl border border-slate-200 dark:border-white/10 p-6 shadow-lg overflow-auto space-y-6">
          {#if !dismissedTips.config}
            <div transition:slide class="p-3.5 bg-primary-500/10 border border-primary-500/30 rounded-xl flex items-start justify-between gap-3 text-xs text-slate-700 dark:text-slate-300">
              <div class="flex items-start gap-2.5">
                <span class="text-base shrink-0">💡</span>
                <div>
                  <p class="font-semibold text-slate-900 dark:text-white mb-0.5">{$t ? $t('config.tip_title') : ''}</p>
                  <p>{$t ? $t('config.tip_desc') : ''}</p>
                </div>
              </div>
              <button on:click={() => dismissTip('config')} class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-xs px-2 py-0.5 rounded hover:bg-black/5 dark:hover:bg-white/5" title={$t ? $t('studio.dismiss_tip') : ''}>✕</button>
            </div>
          {/if}

          <div class="grid grid-cols-1 md:grid-cols-2 gap-6">
            <!-- BLOQUE 1: MOTOR DE PROTECCIÓN -->
            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-4">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300">{$t ? $t('config.block1_title') : ''}</span>

              <div>
                <label for="config-sensitivity-profile-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.sensitivity_label') : ''}</label>
                <select
                  id="config-sensitivity-profile-select"
                  bind:value={activeSensitivityProfile}
                  on:change={() => {
                    localStorage.setItem("sensitivity_profile", activeSensitivityProfile);
                    statusMessage = tr("status.config_saved");
                  }}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white font-medium"
                >
                  <option value="all">{$t ? $t('config.sensitivity_all') : ''}</option>
                  <option value="devops">{$t ? $t('config.sensitivity_devops') : ''}</option>
                  <option value="gdpr">{$t ? $t('config.sensitivity_gdpr') : ''}</option>
                </select>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-1.5">
                  {$t ? $t('config.sensitivity_help') : ''}
                </p>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                <label for="config-output-suffix-input" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.output_suffix_label') : ''}</label>
                <input
                  id="config-output-suffix-input"
                  type="text"
                  bind:value={appConfig.gui.output_suffix}
                  placeholder=".protected"
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white font-mono"
                />
                <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-1">
                  {$t ? $t('config.output_suffix_help') : ''} (<code>doc{appConfig.gui.output_suffix || '.protected'}.docx</code>).
                </p>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                <label for="config-encoded-paste-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.encoded_paste_label') : ''}</label>
                <select
                  id="config-encoded-paste-select"
                  bind:value={appConfig.gui.studio_paste_encoded_mode}
                  on:change={saveSettings}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white font-medium"
                >
                  <option value="clear">{$t ? $t('config.encoded_opt_clear') : ''}</option>
                  <option value="merge">{$t ? $t('config.encoded_opt_merge') : ''}</option>
                  <option value="reencode">{$t ? $t('config.encoded_opt_reencode') : ''}</option>
                </select>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-1">
                  {$t ? $t('config.encoded_paste_help') : ''}
                </p>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                <label for="config-file-selection-mode-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.file_input_mode_label') : ''}</label>
                <select
                  id="config-file-selection-mode-select"
                  bind:value={appConfig.gui.file_selection_mode}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                >
                  <option value="ambos">{$t ? $t('config.file_mode_both') : ''}</option>
                  <option value="arrastrar">{$t ? $t('config.file_mode_drag') : ''}</option>
                  <option value="botones">{$t ? $t('config.file_mode_buttons') : ''}</option>
                </select>
              </div>

              <!-- Exclusión de máscaras de red IPv4 -->
              {#if appConfig.ignore}
                <div class="pt-2 border-t border-slate-200 dark:border-white/5 text-xs space-y-1.5">
                  <label class="flex items-center gap-2 cursor-pointer font-medium text-slate-700 dark:text-slate-300">
                    <input
                      type="checkbox"
                      bind:checked={appConfig.ignore.ignore_netmasks}
                      on:change={saveSettings}
                      class="rounded accent-primary-500"
                    />
                    <span>{$t ? $t('config.exclude_netmasks') : ''}</span>
                  </label>
                  <p class="text-[11px] text-slate-500 dark:text-slate-400 pl-6">
                    {$t ? $t('config.exclude_netmasks_help') : ''}
                  </p>
                </div>

                <!-- Gestión de URLs y Dominios Excluidos -->
                <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                  <div class="flex items-center justify-between">
                    <div>
                      <span class="block text-xs font-medium text-slate-600 dark:text-slate-400">{$t ? $t('config.ignored_domains_label') : ''}</span>
                      <span class="text-[11px] text-slate-500 dark:text-slate-400">
                        {appConfig.ignore?.ignored_domains?.length || 0} {$t ? $t('config.ignored_domains_count') : ''}
                      </span>
                    </div>
                    <button
                      type="button"
                      on:click={openIgnoredDomainsModal}
                      class="px-2.5 py-1.5 rounded-lg bg-primary-500/10 hover:bg-primary-500/20 text-primary-400 border border-primary-500/30 text-xs font-semibold flex items-center gap-1.5 transition"
                    >
                      <span>🌐</span>
                      <span>{$t ? $t('config.btn_manage_exclusions') : ''}</span>
                    </button>
                  </div>
                </div>

                <!-- Aprendizaje Local de Detectores (Zero-PII) y Mejora en GitHub -->
                <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                  <div class="flex items-center justify-between gap-2">
                    <div>
                      <span class="block text-xs font-medium text-slate-600 dark:text-slate-400">{$t ? $t('config.detector_learning_label') : ''}</span>
                      <span class="text-[11px] text-slate-500 dark:text-slate-400">
                        {detectorLearningStore?.rules?.length || 0} {$t ? $t('config.detector_learning_count') : ''}
                      </span>
                    </div>
                    <button
                      type="button"
                      on:click={openLearningReviewModal}
                      class="px-2.5 py-1.5 rounded-lg bg-primary-500/10 hover:bg-primary-500/20 text-primary-600 dark:text-primary-400 border border-primary-500/30 text-xs font-semibold flex items-center gap-1.5 transition shrink-0"
                    >
                      <span>📤</span>
                      <span>{$t ? $t('config.btn_review_send') : ''}</span>
                    </button>
                  </div>
                </div>
              {/if}
            </div>

            <!-- BLOQUE 2: VENTANA Y COMPORTAMIENTO DEL SISTEMA -->
            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-4">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300">{$t ? $t('config.block2_title') : ''}</span>

              <div>
                <label for="config-close-action-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  {$t ? $t('config.close_action_label') : ''}
                </label>
                <select
                  id="config-close-action-select"
                  bind:value={appConfig.gui.close_action}
                  on:change={() => {
                    appConfig.gui.close_to_tray = (appConfig.gui.close_action === "tray");
                    saveSettings();
                  }}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white font-medium"
                >
                  <option value="tray">{$t ? $t('config.close_opt_tray') : ''}</option>
                  <option value="close">{$t ? $t('config.close_opt_exit') : ''}</option>
                </select>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-1.5">
                  {#if appConfig.gui.close_action === 'tray'}
                    {$t ? $t('config.close_help_tray') : ''}
                  {:else}
                    {$t ? $t('config.close_help_exit') : ''}
                  {/if}
                </p>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5 text-xs space-y-1.5">
                <label class="flex items-center gap-2 cursor-pointer font-medium text-slate-700 dark:text-slate-300">
                  <input
                    type="checkbox"
                    bind:checked={appConfig.gui.minimize_to_tray}
                    on:change={saveSettings}
                    class="rounded accent-primary-500"
                  />
                  <span>{$t ? $t('config.minimize_to_tray_label') : ''}</span>
                </label>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 pl-6">
                  {$t ? $t('config.minimize_to_tray_help') : ''}
                </p>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                <label for="config-default-tab-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.default_tab_label') : ''}</label>
                <select
                  id="config-default-tab-select"
                  bind:value={appConfig.gui.default_tab}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                >
                  <option value="studio">{$t ? $t('tabs.studio') : ''}</option>
                  <option value="pairs">{$t ? $t('tabs.pairs') : ''}</option>
                  <option value="vaults">{$t ? $t('tabs.vaults') : ''}</option>
                  <option value="watch">{$t ? $t('tabs.watch') : ''}</option>
                </select>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5 space-y-2 text-xs">
                <span class="block font-medium text-slate-600 dark:text-slate-400">{$t ? $t('config.visible_tabs_label') : ''}</span>
                <div class="grid grid-cols-2 gap-2">
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.tabs.show_studio} class="rounded accent-primary-500" />
                    <span>{$t ? $t('tabs.studio') : ''}</span>
                  </label>
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.tabs.show_pairs} class="rounded accent-primary-500" />
                    <span>{$t ? $t('tabs.pairs') : ''}</span>
                  </label>
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.tabs.show_vaults} class="rounded accent-primary-500" />
                    <span>{$t ? $t('tabs.vaults') : ''}</span>
                  </label>
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.tabs.show_watch} class="rounded accent-primary-500" />
                    <span>{$t ? $t('tabs.watch') : ''}</span>
                  </label>
                </div>
              </div>
            </div>

            <!-- BLOQUE 3: PORTAPAPELES Y NOTIFICACIONES -->
            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-4">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300">{$t ? $t('config.block3_title') : ''}</span>

              <div>
                <label for="config-clip-notify-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.clip_notify_label') : ''}</label>
                <select
                  id="config-clip-notify-select"
                  bind:value={appConfig.gui.clipboard.notification_type}
                  class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                >
                  <option value="native">{$t ? $t('config.clip_notify_native') : ''}</option>
                  <option value="toast">{$t ? $t('config.clip_notify_toast') : ''}</option>
                  <option value="visual_flash">{$t ? $t('config.clip_notify_flash') : ''}</option>
                  <option value="silent">{$t ? $t('config.clip_notify_silent') : ''}</option>
                </select>
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5 space-y-2 text-xs">
                <label class="flex items-center gap-2 cursor-pointer">
                  <input type="checkbox" bind:checked={appConfig.gui.clipboard.auto_clear_enabled} class="rounded accent-primary-500" />
                  <span>{$t ? $t('config.auto_clear_clip_label') : ''}</span>
                </label>

                {#if appConfig.gui.clipboard.auto_clear_enabled}
                  <div class="flex items-center gap-2 pl-6">
                    <span class="text-slate-500">{$t ? $t('config.auto_clear_after') : ''}</span>
                    <input
                      type="number"
                      min="1"
                      max="60"
                      bind:value={appConfig.gui.clipboard.auto_clear_seconds}
                      class="w-16 bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded px-2 py-0.5 text-xs text-slate-900 dark:text-white text-center font-mono"
                    />
                    <span class="text-slate-500">{$t ? $t('config.auto_clear_seconds') : ''}</span>
                  </div>
                {/if}
              </div>

              <div class="pt-2 border-t border-slate-200 dark:border-white/5 text-xs">
                <label class="flex items-center gap-2 cursor-pointer">
                  <input type="checkbox" bind:checked={appConfig.gui.show_cli_dock} class="rounded accent-primary-500" />
                  <span>{$t ? $t('config.show_cli_dock_label') : ''}</span>
                </label>
              </div>
            </div>

            <!-- BLOQUE 4: APARIENCIA, IDIOMA Y SEGURIDAD -->
            <div class="p-4 bg-slate-50 dark:bg-slate-950/60 rounded-xl border border-slate-200 dark:border-white/5 space-y-4">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300">{$t ? $t('config.block4_title') : ''}</span>

              <div class="space-y-3">
                <!-- Selector de Idioma -->
                <div>
                  <label for="config-language-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                    {$t ? $t('config.language') : ''}:
                  </label>
                  <select
                    id="config-language-select"
                    bind:value={appConfig.general.language}
                    on:change={() => {
                      if (appConfig.general && appConfig.general.language) {
                        $locale = appConfig.general.language;
                      }
                      saveSettings();
                    }}
                    class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white font-medium"
                  >
                    <option value="en">English</option>
                    <option value="es">Español</option>
                    <option value="fr">Français</option>
                    <option value="de">Deutsch</option>
                    <option value="it">Italiano</option>
                    <option value="zh">简体中文</option>
                  </select>
                  <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-1">
                    {$t ? $t('config.language_help') : ''}
                  </p>
                </div>

                <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                  <label for="config-theme-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.theme') : ''}:</label>
                  <select
                    id="config-theme-select"
                    bind:value={appConfig.gui.theme}
                    on:change={applyThemeFromConfig}
                    class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                  >
                    <option value="system">{$t ? $t('config.theme_system') : ''}</option>
                    <option value="dark">{$t ? $t('config.theme_dark') : ''}</option>
                    <option value="light">{$t ? $t('config.theme_light') : ''}</option>
                  </select>
                </div>

                <div>
                  <span class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-2">{$t ? $t('config.accent_color_label') : ''}</span>
                  <div class="grid grid-cols-2 sm:grid-cols-5 gap-2">
                    {#each [
                      { id: 'cyan', label: $t ? $t('config.accent_cyan') : '', color: 'bg-cyan-500' },
                      { id: 'emerald', label: $t ? $t('config.accent_emerald') : '', color: 'bg-emerald-500' },
                      { id: 'cobalt', label: $t ? $t('config.accent_cobalt') : '', color: 'bg-blue-600' },
                      { id: 'purple', label: $t ? $t('config.accent_purple') : '', color: 'bg-purple-600' },
                      { id: 'amber', label: $t ? $t('config.accent_amber') : '', color: 'bg-amber-500' }
                    ] as palette}
                      <button
                        type="button"
                        on:click={() => {
                          appConfig.gui.accent_color = palette.id;
                          applyAccentFromConfig();
                        }}
                        class="flex flex-col items-center gap-1 p-2 rounded-xl border text-center transition {appConfig.gui.accent_color === palette.id ? 'border-primary-500 bg-primary-500/10 ring-1 ring-primary-500' : 'border-slate-200 dark:border-white/10 hover:bg-black/5 dark:hover:bg-white/5'}"
                      >
                        <span class="w-5 h-5 rounded-full {palette.color} shadow-sm border-2 border-white dark:border-slate-900 flex items-center justify-center text-white text-[10px] font-bold">
                          {#if appConfig.gui.accent_color === palette.id}✓{/if}
                        </span>
                        <span class="text-[11px] font-semibold text-slate-800 dark:text-slate-200">{palette.label}</span>
                      </button>
                    {/each}
                  </div>
                </div>

                <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
                  <div>
                    <label for="config-font-size-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.font_size') : ''}:</label>
                    <select
                      id="config-font-size-select"
                      bind:value={appConfig.gui.font_size}
                      class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                    >
                      <option value="small">{$t ? $t('config.font_small') : ''}</option>
                      <option value="medium">{$t ? $t('config.font_medium') : ''}</option>
                      <option value="large">{$t ? $t('config.font_large') : ''}</option>
                    </select>
                  </div>

                  <div>
                    <label for="config-toolbar-style-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.toolbar_style_label') : ''}</label>
                    <select
                      id="config-toolbar-style-select"
                      bind:value={toolbarButtonStyle}
                      on:change={() => localStorage.setItem("toolbar_button_style", toolbarButtonStyle)}
                      class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                    >
                      <option value="both">{$t ? $t('config.toolbar_both') : ''}</option>
                      <option value="icons_only">{$t ? $t('config.toolbar_icons') : ''}</option>
                      <option value="text_only">{$t ? $t('config.toolbar_text') : ''}</option>
                    </select>
                  </div>
                </div>

                <div class="pt-2 border-t border-slate-200 dark:border-white/5">
                  <label for="config-auto-lock-select" class="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('config.auto_lock_label') : ''}</label>
                  <select
                    id="config-auto-lock-select"
                    bind:value={appConfig.gui.auto_lock_minutes}
                    class="w-full bg-slate-100 dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-white"
                  >
                    <option value={0}>{$t ? $t('config.auto_lock_0') : ''}</option>
                    <option value={1}>{$t ? $t('config.auto_lock_1') : ''}</option>
                    <option value={5}>{$t ? $t('config.auto_lock_5') : ''}</option>
                    <option value={15}>{$t ? $t('config.auto_lock_15') : ''}</option>
                    <option value={30}>{$t ? $t('config.auto_lock_30') : ''}</option>
                  </select>
                </div>

                <div class="pt-2 border-t border-slate-200 dark:border-white/5 text-xs space-y-2">
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.privacy_blur} class="rounded accent-primary-500" />
                    <span>{$t ? $t('config.privacy_blur') : ''}</span>
                  </label>
                  <label class="flex items-center gap-2 cursor-pointer">
                    <input type="checkbox" bind:checked={appConfig.gui.show_token_badges} on:change={() => { showTokenBadges = appConfig.gui.show_token_badges; }} class="rounded accent-primary-500" />
                    <span>{$t ? $t('config.show_badges') : ''}</span>
                  </label>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    {/if}
  </div>

  <!-- BARRA INFERIOR DE COMANDO CLI EN VIVO (Conmutable) -->
  {#if appConfig.gui.show_cli_dock}
    <div class="h-9 bg-slate-900 dark:bg-black/90 border-t border-slate-800 dark:border-white/10 px-4 flex items-center justify-between text-[11px] font-mono shrink-0 z-10">
      <div class="flex items-center gap-2 overflow-hidden">
        <span class="text-primary-400 font-bold">$</span>
        <span class="text-slate-300 truncate select-text">{currentCliCommand}</span>
      </div>
      <button
        on:click={copyCurrentCliCommand}
        class="text-xs text-primary-400 hover:text-primary-300 font-semibold px-2 py-0.5 rounded bg-primary-500/10 border border-primary-500/20 transition shrink-0"
        title={$t ? $t('footer.copy_cli_tooltip') : ''}
      >
        {$t ? $t('footer.copy_cli') : ''}
      </button>
    </div>
  {/if}

  <!-- BARRA DE ESTADO INFERIOR MODULAR TIPO IDE -->
  <footer class="h-7 bg-slate-200/90 dark:bg-slate-950 border-t border-slate-300 dark:border-white/10 px-3 flex items-center justify-between text-[11px] text-slate-600 dark:text-slate-400 shrink-0 select-none">
    <!-- Izquierda: Estado general / Mensaje activo -->
    <div class="flex items-center gap-2 truncate flex-1 mr-4">
      <span class="truncate select-text">{statusMessage}</span>
    </div>

    <!-- Derecha: Cápsulas modulares tipo VS Code / JetBrains -->
    <div class="flex items-center gap-1.5 shrink-0 font-mono text-[10px]">
      <!-- Bóveda activa -->
      <div class="flex items-center gap-1.5 px-2 py-0.5 rounded bg-slate-300/60 dark:bg-white/5 border border-slate-300/40 dark:border-white/5" title={$t ? $t('footer.active_vault_tooltip') : ''}>
        <span class="w-1.5 h-1.5 rounded-full {isVaultUnlocked ? 'bg-emerald-500 animate-pulse' : 'bg-amber-500'}"></span>
        <span class="font-semibold text-slate-700 dark:text-slate-300">{vaultPath ? getPathBaseName(vaultPath) : 'default.lexi'}</span>
      </div>

      <!-- Arquitectura Zero-Knowledge -->
      <div class="hidden sm:flex items-center gap-1 px-2 py-0.5 rounded bg-slate-300/60 dark:bg-white/5 border border-slate-300/40 dark:border-white/5" title={$t ? $t('footer.zero_knowledge_tooltip') : ''}>
        <span>🛡️</span> Zero-Knowledge
      </div>

      <!-- Formato de entrada detectado -->
      <div class="hidden md:flex items-center gap-1 px-2 py-0.5 rounded bg-primary-500/10 text-primary-700 dark:text-primary-300 border border-primary-500/20" title={$t ? $t('footer.detected_format_tooltip') : ''}>
        <span>⚡</span> {detectedInputFormat}
      </div>

      <!-- Rendimiento / Telemetría del último reporte -->
      {#if lastReport}
        <div class="hidden lg:flex items-center gap-1 px-2 py-0.5 rounded bg-emerald-500/10 text-emerald-700 dark:text-emerald-400 border border-emerald-500/20" title={$t ? $t('footer.performance_tooltip') : ''}>
          <span>⚡</span> {lastReport.elapsed_ms.toFixed(1)}ms · {lastReport.replacements_applied} repl.
        </div>
      {/if}

      <!-- Modo de Privacidad (Exclusivo en vistas con tokens: Studio, Pares, Portapapeles) -->
      {#if activeTab === 'studio' || activeTab === 'pairs' || activeTab === 'watch'}
        <div class="hidden sm:flex items-center gap-1 px-2 py-0.5 rounded bg-slate-300/60 dark:bg-white/5 border border-slate-300/40 dark:border-white/5" title={$t ? $t('footer.privacy_tooltip') : ''}>
          <span>{privacyBlur ? `🕶️ ${$t ? $t('footer.privacy_protected') : ''}` : `👁️ ${$t ? $t('footer.privacy_normal') : ''}`}</span>
        </div>
      {/if}

      <!-- Codificación y Versión -->
      <div class="px-2 py-0.5 rounded bg-slate-300/60 dark:bg-white/5 border border-slate-300/40 dark:border-white/5 text-slate-500 dark:text-slate-400">
        UTF-8
      </div>
      <div class="px-2 py-0.5 rounded bg-primary-600/15 text-primary-700 dark:text-primary-400 font-semibold border border-primary-500/20">
        v{appVersion}
      </div>
    </div>
  </footer>

  <!-- MODAL DE DESBLOQUEO INMEDIATO DE BÓVEDA -->
  {#if showUnlockModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-amber-500/10 border border-amber-500/20 text-amber-500 flex items-center justify-center text-xl">
            🔒
          </div>
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.unlock_title') : ''}</h3>
            <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('modals.unlock_subtitle') : ''}</p>
          </div>
        </div>

        <div class="p-3 bg-slate-50 dark:bg-slate-950 rounded-xl border border-slate-200 dark:border-white/5 text-xs font-mono text-slate-600 dark:text-slate-400 truncate">
          {$t ? $t('modals.path_label') : ''} {unlockTargetVault || vaultPath}
        </div>

        {#if unlockError}
          <div class="p-2.5 bg-rose-500/10 border border-rose-500/30 rounded-xl text-rose-600 dark:text-rose-400 text-xs font-medium">
            ❌ {unlockError}
          </div>
        {/if}

        <form on:submit|preventDefault={handleUnlockVaultSubmit} class="space-y-4">
          <div>
            <div class="flex items-center justify-between mb-1">
              <label for="unlock-pwd-input" class="block text-xs font-semibold text-slate-700 dark:text-slate-300">{$t ? $t('modals.unlock_pwd_label') : ''}</label>
              <button
                type="button"
                on:click={() => openHelp('password_why')}
                class="text-[11px] text-primary-600 dark:text-primary-400 hover:underline flex items-center gap-1"
              >
                <span>🔐</span> {$t ? $t('vaults.why_password_btn') : ''}
              </button>
            </div>
            <input
              id="unlock-pwd-input"
              use:autofocus
              type="password"
              bind:value={unlockPassword}
              placeholder={$t ? $t('modals.unlock_pwd_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-slate-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-primary-500"
            />
          </div>

          <div class="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              on:click={handleCancelUnlock}
              class="px-4 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs font-semibold rounded-xl border border-slate-300 dark:border-white/10 transition"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-lg shadow-primary-500/20"
            >
              {$t ? $t('modals.unlock_btn') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL DE INICIALIZACIÓN DE BÓVEDA PRINCIPAL -->
  {#if showInitVaultModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-primary-500/10 border border-primary-500/20 text-primary-500 flex items-center justify-center text-xl">
            🔒
          </div>
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.init_title') : ''}</h3>
            <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('modals.init_subtitle') : ''}</p>
          </div>
        </div>

        <div class="p-3 bg-slate-50 dark:bg-slate-950 rounded-xl border border-slate-200 dark:border-white/5 text-xs font-mono text-slate-600 dark:text-slate-400 truncate">
          {$t ? $t('config.file_label') : ''} {initVaultTarget || vaultPath || 'default.lexi'}
        </div>

        <form on:submit|preventDefault={handleInitVaultSubmit} class="space-y-4">
          <div>
            <div class="flex items-center justify-between mb-1">
              <label for="init-vault-pwd" class="block text-xs font-semibold text-slate-700 dark:text-slate-300">{$t ? $t('modals.enc_pwd_required_label') : ''}</label>
              <button
                type="button"
                on:click={() => openHelp('password_why')}
                class="text-[11px] text-primary-600 dark:text-primary-400 hover:underline flex items-center gap-1"
              >
                <span>🔐</span> {$t ? $t('vaults.why_password_btn') : ''}
              </button>
            </div>
            <input
              id="init-vault-pwd"
              use:autofocus
              type="password"
              bind:value={initVaultPassword}
              placeholder={$t ? $t('modals.init_pwd_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-slate-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-primary-500"
            />
            <p class="text-[11px] text-slate-400 mt-1">{$t ? $t('modals.init_crypto_note') : ''}</p>
          </div>

          <div class="flex items-center justify-end gap-2 pt-2">
            <button
              type="submit"
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-lg shadow-primary-500/20"
            >
              {$t ? $t('modals.init_btn') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL AÑADIR PAR MANUAL -->
  {#if showAddPairModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-lg w-full shadow-2xl space-y-4">
        <div class="flex items-center justify-between">
          <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
            <span>➕</span> {$t ? $t('modals.add_pair_title') : ''}
          </h3>
          <button
            type="button"
            on:click={openLearningReviewModal}
            class="text-[11px] text-slate-500 hover:text-primary-600 dark:hover:text-primary-400 flex items-center gap-1 transition"
            title={$t ? $t('modals.add_pair_learning_tooltip') : ''}
          >
            <span>🧠</span> {$t ? $t('pairs.learning_btn') : ''} ({detectorLearningStore?.rules?.length || 0})
          </button>
        </div>

        <form on:submit|preventDefault={handleAddPairSubmit} class="space-y-3.5 text-xs">
          <div>
            <label for="add-pair-orig-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.add_pair_orig_label') : ''}</label>
            <input
              id="add-pair-orig-input"
              use:autofocus
              type="text"
              bind:value={newPairOriginal}
              on:input={handleAddPairOriginalInput}
              placeholder={$t ? $t('modals.add_pair_orig_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white font-mono focus:ring-1 focus:ring-primary-500 {privacyBlur ? 'privacy-blurred' : ''}"
            />
          </div>

          <div>
            <label for="add-pair-type-select" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.add_pair_cat_label') : ''}</label>
            <select
              id="add-pair-type-select"
              bind:value={newPairType}
              on:change={handleAddPairCategoryChange}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white font-sans font-medium"
            >
              <option value="Auto">✨ {$t ? $t('modals.add_pair_cat_auto') : ''}</option>
              <option value="Identity">🪪 {$t ? $t('modals.add_pair_cat_identity') : ''}</option>
              <option value="Network">🌐 {$t ? $t('modals.add_pair_cat_network') : ''}</option>
              <option value="GenericToken">🏷️ {$t ? $t('detectors.generic_token') : ''}</option>
            </select>

            {#if newPairOriginal.trim()}
              <div class="mt-2 p-2.5 rounded-xl bg-slate-100/90 dark:bg-slate-950/80 border border-slate-200 dark:border-white/10 flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-1.5 min-w-0">
                  <span class="text-[11px] text-slate-500 dark:text-slate-400">{$t ? $t('modals.add_pair_detected') : ''}</span>
                  <span class="px-2 py-0.5 rounded-md bg-primary-500/15 text-primary-700 dark:text-primary-300 border border-primary-500/30 font-semibold text-[11px] truncate">
                    {getFriendlyDetectorLabel(currentAddPairDetection.resolvedType)}
                  </span>
                  {#if currentAddPairDetection.fromLearning && !newPairManualOverride}
                    <span class="text-[10px] px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-700 dark:text-emerald-400 font-semibold" title={$t ? $t('modals.add_pair_learned_tooltip') : ''}>
                      🧠 {$t ? $t('modals.add_pair_learned_badge') : ''}
                    </span>
                  {/if}
                </div>

                <div class="flex items-center gap-1.5">
                  {#if newPairDetectionConfirmed}
                    <span class="text-[11px] text-emerald-600 dark:text-emerald-400 font-semibold px-2 py-0.5">
                      ✓ {$t ? $t('modals.add_pair_confirmed') : ''}
                    </span>
                  {:else}
                    <button
                      type="button"
                      on:click={confirmCurrentPairDetection}
                      class="px-2 py-1 rounded-lg bg-emerald-500/10 hover:bg-emerald-500/20 text-emerald-700 dark:text-emerald-400 border border-emerald-500/30 text-[11px] font-semibold transition"
                      title={$t ? $t('modals.add_pair_correct_tooltip') : ''}
                    >
                      👍 {$t ? $t('modals.add_pair_correct_btn') : ''}
                    </button>
                  {/if}

                  <select
                    aria-label={$t ? $t('modals.add_pair_override_label') : ''}
                    value={newPairManualOverride}
                    on:change={handleAddPairOverrideChange}
                    class="bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2 py-1 text-[11px] text-slate-700 dark:text-slate-200"
                    title={$t ? $t('modals.add_pair_override_tooltip') : ''}
                  >
                    <option value="">✏️ {$t ? $t('modals.add_pair_override_label') : ''}</option>
                    <option value="Username">{$t ? $t('detectors.username') : ''}</option>
                    <option value="PersonName">{$t ? $t('detectors.person_name') : ''}</option>
                    <option value="Address">{$t ? $t('detectors.address') : ''}</option>
                    <option value="Telephone">{$t ? $t('detectors.telephone') : ''}</option>
                    <option value="IP">{$t ? $t('detectors.ip') : ''}</option>
                    <option value="Email">{$t ? $t('detectors.email') : ''}</option>
                    <option value="SpanishDniNie">{$t ? $t('detectors.dni_nie') : ''}</option>
                    <option value="DomainFqdn">{$t ? $t('detectors.domain_fqdn') : ''}</option>
                    <option value="CreditCard">{$t ? $t('detectors.credit_card') : ''}</option>
                    <option value="GuidUuid">{$t ? $t('detectors.guid_uuid') : ''}</option>
                    <option value="GenericToken">{$t ? $t('detectors.generic_token') : ''}</option>
                  </select>
                </div>
              </div>
            {/if}
          </div>

          <div>
            <div class="flex items-center justify-between mb-1">
              <label for="add-pair-pseudo-input" class="block font-medium text-slate-600 dark:text-slate-400">{$t ? $t('modals.add_pair_pseudo_label') : ''}</label>
              <button
                type="button"
                on:click={regenerateAddPairPseudo}
                class="text-[11px] text-primary-600 dark:text-primary-400 hover:underline flex items-center gap-1 font-semibold"
                title={$t ? $t('modals.add_pair_regenerate_tooltip') : ''}
              >
                <span>⚡ {$t ? $t('modals.add_pair_regenerate') : ''}</span>
              </button>
            </div>
            <input
              id="add-pair-pseudo-input"
              type="text"
              bind:value={newPairPseudo}
              on:input={handleAddPairPseudoManualInput}
              placeholder={$t ? $t('modals.add_pair_pseudo_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white font-mono focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div class="flex items-center justify-end gap-2 pt-3">
            <button
              type="button"
              on:click={() => (showAddPairModal = false)}
              class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20"
            >
              {$t ? $t('modals.add_pair_save_btn') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- Modal de Confirmación de Coincidencias Parciales -->
  {#if showPartialMatchModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-lg w-full shadow-2xl space-y-4">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <span>🔍</span> {$t ? $t('modals.partial_match_title') : ''}
        </h3>
        <p class="text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
          {$t ? $t('modals.partial_match_desc') : ''}
        </p>

        <div class="max-h-60 overflow-y-auto divide-y divide-slate-200 dark:divide-white/10 border border-slate-200 dark:border-white/10 rounded-xl">
          {#each partialMatchCandidates as cand}
            <label class="flex items-center justify-between gap-3 p-2.5 text-xs hover:bg-slate-50 dark:hover:bg-white/5 cursor-pointer">
              <div class="flex items-center gap-2.5 min-w-0">
                <input type="checkbox" bind:checked={cand.selected} class="rounded accent-primary-500" />
                <span class="font-mono font-semibold text-amber-600 dark:text-amber-300 truncate">{cand.fullWord}</span>
              </div>
              <span class="text-[11px] text-slate-500 dark:text-slate-400 shrink-0">
                ({cand.matchedPart} · {getFriendlyDetectorLabel(cand.detectorType)})
              </span>
            </label>
          {/each}
        </div>

        <div class="flex items-center justify-end gap-2 pt-2">
          <button
            type="button"
            disabled={applyingPartialMatches}
            on:click={dismissPartialMatchModal}
            class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10 text-xs"
          >
            {$t ? $t('modals.partial_match_skip') : ''}
          </button>
          <button
            type="button"
            disabled={applyingPartialMatches}
            on:click={confirmPartialMatchProtection}
            class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20 text-xs disabled:opacity-50"
          >
            {$t ? $t('modals.partial_match_confirm') : ''}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL CREAR NUEVA BÓVEDA -->
  {#if showCreateVaultModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <span>➕</span> {$t ? $t('modals.create_vault_title') : ''}
        </h3>
        
        <form on:submit|preventDefault={handleCreateVaultSubmit} class="space-y-3 text-xs">
          <div>
            <label for="create-vault-name-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.create_vault_name_label') : ''}</label>
            <input
              id="create-vault-name-input"
              use:autofocus
              type="text"
              bind:value={newVaultName}
              placeholder={$t ? $t('modals.create_vault_name_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white font-mono focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div>
            <label for="create-vault-pwd-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.enc_pwd_required_label') : ''}</label>
            <input
              id="create-vault-pwd-input"
              type="password"
              bind:value={newVaultPassword}
              placeholder={$t ? $t('modals.create_vault_pwd_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div class="flex items-center justify-end gap-2 pt-3">
            <button
              type="button"
              on:click={() => (showCreateVaultModal = false)}
              class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20"
            >
              {$t ? $t('modals.create_vault_btn') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL RENOMBRAR BÓVEDA -->
  {#if showRenameVaultModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <span>✏️</span> {$t ? $t('modals.rename_vault_title') : ''}
        </h3>
        
        <form on:submit|preventDefault={handleRenameVaultSubmit} class="space-y-3 text-xs">
          <div>
            <label for="rename-vault-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.rename_vault_label') : ''}</label>
            <input
              id="rename-vault-input"
              use:autofocus
              type="text"
              bind:value={renameNewVaultName}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white font-mono focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div class="flex items-center justify-end gap-2 pt-3">
            <button
              type="button"
              on:click={() => (showRenameVaultModal = false)}
              class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20"
            >
              {$t ? $t('common.save') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL PONER / CAMBIAR CONTRASEÑA DE BÓVEDA -->
  {#if showVaultPasswordModal && vaultPasswordTarget}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <span>🔑</span>
          {vaultPasswordTarget.is_encrypted
            ? ($t ? $t('modals.vault_pwd_change_title') : '')
            : ($t ? $t('modals.vault_pwd_set_title') : '')}
        </h3>
        <p class="text-xs text-slate-500 dark:text-slate-400 font-mono truncate" title={vaultPasswordTarget.name}>
          {vaultPasswordTarget.name}
        </p>

        <form on:submit|preventDefault={handleVaultPasswordSubmit} class="space-y-3 text-xs">
          {#if vaultPasswordTarget.is_encrypted}
            <div>
              <label for="vault-current-pwd-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">
                {$t ? $t('modals.vault_pwd_current_label') : ''}
              </label>
              <input
                id="vault-current-pwd-input"
                use:autofocus
                type="password"
                bind:value={vaultCurrentPassword}
                autocomplete="current-password"
                class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white focus:ring-1 focus:ring-primary-500"
              />
            </div>
          {/if}

          <div>
            <label for="vault-new-pwd-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">
              {$t ? $t('modals.vault_pwd_new_label') : ''}
            </label>
            <input
              id="vault-new-pwd-input"
              use:autofocus={!vaultPasswordTarget.is_encrypted}
              type="password"
              bind:value={vaultNewPassword}
              autocomplete="new-password"
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div>
            <label for="vault-confirm-pwd-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">
              {$t ? $t('modals.vault_pwd_confirm_label') : ''}
            </label>
            <input
              id="vault-confirm-pwd-input"
              type="password"
              bind:value={vaultConfirmPassword}
              autocomplete="new-password"
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white focus:ring-1 focus:ring-primary-500"
            />
          </div>

          {#if vaultPasswordError}
            <div class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-600 dark:text-rose-400 text-xs font-medium">
              {vaultPasswordError}
            </div>
          {/if}

          <div class="flex items-center justify-end gap-2 pt-3">
            <button
              type="button"
              disabled={changingVaultPassword}
              on:click={() => (showVaultPasswordModal = false)}
              class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              disabled={changingVaultPassword}
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20 disabled:opacity-50"
            >
              {$t ? $t('common.save') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL COPIA DE SEGURIDAD BZIP2 -->
  {#if showBackupModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-md w-full shadow-2xl space-y-4">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <span>📦</span> {$t ? $t('modals.backup_title') : ''}
        </h3>
        <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('modals.backup_desc') : ''}</p>
        
        <form on:submit|preventDefault={handleCreateBackup} class="space-y-3 text-xs">
          <div>
            <label for="backup-pwd-modal-input" class="block font-medium text-slate-600 dark:text-slate-400 mb-1">{$t ? $t('modals.backup_pwd_label') : ''}</label>
            <input
              id="backup-pwd-modal-input"
              use:autofocus
              type="password"
              bind:value={backupPassword}
              placeholder={$t ? $t('modals.backup_pwd_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-slate-900 dark:text-white focus:ring-1 focus:ring-primary-500"
            />
          </div>

          <div class="flex items-center justify-end gap-2 pt-3">
            <button
              type="button"
              on:click={() => (showBackupModal = false)}
              class="px-4 py-2 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-300 font-semibold rounded-xl border border-slate-300 dark:border-white/10"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="submit"
              class="px-5 py-2 bg-amber-600 hover:bg-amber-500 text-slate-950 font-bold rounded-xl shadow-md shadow-amber-500/20"
            >
              {$t ? $t('modals.backup_btn') : ''}
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- MODAL DE LOGS Y DEPURACIÓN -->
  {#if showLogsModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-4xl w-full h-[80vh] flex flex-col shadow-2xl">
        <div class="p-4 border-b border-slate-200 dark:border-white/10 flex items-center justify-between">
          <div class="flex items-center gap-3">
            <div class="w-10 h-10 rounded-xl bg-amber-500/10 border border-amber-500/20 text-amber-500 flex items-center justify-center text-xl shrink-0">
              🐞
            </div>
            <div>
              <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.logs_title') : ''}</h3>
              <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('modals.logs_subtitle') : ''}</p>
            </div>
          </div>
          
          <div class="flex items-center gap-2">
            <button
              on:click={() => openHelp('logs')}
              class="px-2.5 py-1.5 text-xs font-semibold rounded-xl bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 border border-slate-300 dark:border-white/10 flex items-center gap-1 transition"
              title={$t ? $t('modals.logs_help_tooltip') : ''}
            >
              <span>❔</span> {$t ? $t('header.help') : ''}
            </button>
            <button
              on:click={toggleDebugMode}
              class="text-xs px-3 py-1.5 rounded-xl border font-semibold transition {debugMode ? 'bg-amber-500/20 border-amber-500/40 text-amber-600 dark:text-amber-400' : 'bg-slate-100 dark:bg-white/5 border-slate-300 dark:border-white/10 text-slate-700 dark:text-slate-300'}"
            >
              {debugMode ? ($t ? $t('modals.logs_debug_on') : '') : ($t ? $t('modals.logs_debug_off') : '')}
            </button>
            <button
              on:click={closeLogsModal}
              class="w-8 h-8 rounded-xl text-sm flex items-center justify-center text-slate-400 hover:text-slate-600 dark:hover:text-white hover:bg-black/5 dark:hover:bg-white/5 transition"
              title={$t ? $t('common.close') : ''}
            >
              ✕
            </button>
          </div>
        </div>

        <div class="p-3 border-b border-slate-200 dark:border-white/5 flex items-center justify-between gap-3 text-xs bg-slate-50 dark:bg-slate-950/60">
          <div class="flex items-center gap-2">
            <span>{$t ? $t('modals.logs_level_label') : ''}</span>
            <select bind:value={logFilterLevel} class="bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded px-2 py-1 text-xs">
              <option value="all">{$t ? $t('modals.logs_level_all') : ''}</option>
              <option value="debug">DEBUG</option>
              <option value="info">INFO</option>
              <option value="warn">WARN</option>
              <option value="error">ERROR</option>
            </select>
            <input
              type="text"
              bind:value={logSearch}
              placeholder={$t ? $t('modals.logs_search_placeholder') : ''}
              class="bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded px-2 py-1 text-xs w-48"
            />
          </div>

          <div class="flex items-center gap-2">
            <button on:click={copyDebugLogs} class="px-2.5 py-1 bg-slate-200 dark:bg-white/10 rounded hover:bg-slate-300 dark:hover:bg-white/20 text-xs font-medium">{$t ? $t('studio.btn_copy') : ''}</button>
            <button on:click={clearDebugLogs} class="px-2.5 py-1 bg-rose-500/10 border border-rose-500/20 text-rose-600 dark:text-rose-400 rounded text-xs font-medium">{$t ? $t('studio.btn_clear') : ''}</button>
          </div>
        </div>

        <div class="flex-1 p-3 overflow-auto bg-slate-950 font-mono text-[11px] text-slate-300 space-y-1 select-text smooth-scroll-tokens">
          {#each debugLogs.filter(l => (logFilterLevel === 'all' || l.level.toLowerCase() === logFilterLevel) && (!logSearch || l.message.toLowerCase().includes(logSearch.toLowerCase()))) as log}
            <div class="flex items-start gap-2 leading-relaxed hover:bg-white/5 p-0.5 rounded">
              <span class="text-slate-500 shrink-0">{log.timestamp}</span>
              <span class="px-1 rounded text-[10px] font-bold shrink-0 {log.level === 'DEBUG' ? 'bg-cyan-500/20 text-cyan-400' : log.level === 'INFO' ? 'bg-emerald-500/20 text-emerald-400' : log.level === 'WARN' ? 'bg-amber-500/20 text-amber-400' : 'bg-rose-500/20 text-rose-400'}">{log.level}</span>
              <span class="text-slate-400 shrink-0">[{log.target}]</span>
              <span class="text-slate-200 break-all">{log.message}</span>
            </div>
          {:else}
            <div class="p-8 text-center text-slate-500">{$t ? $t('modals.logs_empty') : ''}</div>
          {/each}
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL DE AYUDA CONTEXTUAL Y GUÍA DE USUARIO -->
  {#if activeHelpTab}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <button
        type="button"
        class="fixed inset-0 bg-slate-950/80 backdrop-blur-md w-full h-full cursor-default"
        on:click={closeHelp}
        aria-label={$t ? $t('common.close') : ''}
      ></button>
      <div in:slide={{ duration: 200 }} class="relative z-10 bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-3xl w-full max-h-[85vh] flex flex-col shadow-2xl overflow-hidden">
        <!-- Cabecera del modal de ayuda -->
        <div class="p-4 border-b border-slate-200 dark:border-white/10 flex items-center justify-between bg-slate-50 dark:bg-slate-950/60">
          <div class="flex items-center gap-3">
            <div class="w-10 h-10 rounded-xl bg-primary-500/10 border border-primary-500/20 text-primary-500 flex items-center justify-center text-xl shrink-0">
              📘
            </div>
            <div>
              <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('help.title') : ''}</h3>
              <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('help.subtitle') : ''}</p>
            </div>
          </div>
          <button
            on:click={closeHelp}
            class="w-8 h-8 rounded-xl text-sm flex items-center justify-center text-slate-400 hover:text-slate-600 dark:hover:text-white hover:bg-black/5 dark:hover:bg-white/5 transition"
            title={$t ? $t('common.close') : ''}
          >
            ✕
          </button>
        </div>

        <!-- Selector de Tema de Ayuda -->
        <div class="flex flex-wrap items-center gap-1.5 px-4 py-2 border-b border-slate-200 dark:border-white/5 bg-slate-100/50 dark:bg-black/20 text-xs">
          <button
            on:click={() => (activeHelpTab = "studio")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'studio' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            ✨ {$t ? $t('tabs.studio') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "pairs")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'pairs' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            📑 {$t ? $t('tabs.pairs') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "vaults")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'vaults' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            🗄️ {$t ? $t('tabs.vaults') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "watch")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'watch' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            📋 {$t ? $t('tabs.watch') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "config")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'config' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            ⚙️ {$t ? $t('tabs.config') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "password_why")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'password_why' ? 'bg-amber-500/20 text-amber-600 dark:text-amber-400 font-bold border border-amber-500/40' : 'text-amber-600/80 dark:text-amber-400/80 hover:text-amber-600 dark:hover:text-amber-300'}"
          >
            🔐 {$t ? $t('vaults.why_password_btn') : ''}
          </button>
          <button
            on:click={() => (activeHelpTab = "logs")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'logs' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            🐞 Logs
          </button>
          <button
            on:click={() => (activeHelpTab = "shortcuts")}
            class="px-2.5 py-1 rounded-lg font-medium transition {activeHelpTab === 'shortcuts' ? 'bg-primary-500/20 text-primary-600 dark:text-primary-300 font-bold border border-primary-500/30' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-white'}"
          >
            ⌨️ {$t ? $t('help.tab_shortcuts') : ''}
          </button>
        </div>

        <!-- Contenido Específico del Tema -->
        <div class="flex-1 p-6 overflow-auto text-xs text-slate-700 dark:text-slate-300 space-y-4 select-text leading-relaxed smooth-scroll-tokens">
          {#if activeHelpTab === "studio"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>✨</span> {$t ? $t('help.studio_h4') : ''}
              </h4>
              <p>{$t ? $t('help.studio_p1') : ''}</p>
              
              <div class="p-3.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5 space-y-2">
                <p class="font-bold text-slate-900 dark:text-white">{$t ? $t('help.studio_workflow_title') : ''}</p>
                <ol class="list-decimal list-inside space-y-1.5 pl-1">
                  <li>{$t ? $t('help.studio_wf1') : ''}</li>
                  <li>{$t ? $t('help.studio_wf2') : ''}</li>
                  <li>{$t ? $t('help.studio_wf3') : ''}</li>
                  <li>{$t ? $t('help.studio_wf4') : ''}</li>
                  <li>{$t ? $t('help.studio_wf5') : ''}</li>
                  <li>{$t ? $t('help.studio_wf6') : ''}</li>
                </ol>
              </div>

              <div class="p-3 bg-primary-500/10 border border-primary-500/20 rounded-xl space-y-1">
                <p class="font-bold text-primary-700 dark:text-primary-300">📄 {$t ? $t('help.studio_pandoc_title') : ''}</p>
                <p>{$t ? $t('help.studio_pandoc_desc') : ''}</p>
              </div>

              <div class="p-3.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5 space-y-2">
                <p class="font-bold text-slate-900 dark:text-white flex items-center gap-1.5">
                  <span>🔍</span> {$t ? $t('help.studio_audit_title') : ''}
                </p>
                <p>{$t ? $t('help.studio_audit_desc') : ''}</p>
              </div>

              <div class="p-3 bg-slate-100 dark:bg-slate-950/70 border border-slate-200 dark:border-white/5 rounded-xl flex items-center justify-between gap-3">
                <div class="flex items-center gap-2">
                  <span class="text-base">⌨️</span>
                  <span>{$t ? $t('help.studio_kbd_prompt') : ''}</span>
                </div>
                <button
                  on:click={() => (activeHelpTab = "shortcuts")}
                  class="px-2.5 py-1 bg-primary-500/20 text-primary-600 dark:text-primary-300 rounded-lg font-bold border border-primary-500/30 hover:bg-primary-500/30 transition shrink-0"
                >
                  {$t ? $t('help.studio_kbd_btn') : ''}
                </button>
              </div>
            </div>

          {:else if activeHelpTab === "pairs"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>📑</span> {$t ? $t('help.pairs_h4') : ''}
              </h4>
              <p>{$t ? $t('help.pairs_p1') : ''}</p>
              
              <div class="space-y-2">
                <p><strong>{$t ? $t('help.pairs_ops_title') : ''}</strong></p>
                <ul class="list-disc list-inside space-y-1 pl-1">
                  <li>{$t ? $t('help.pairs_op1') : ''}</li>
                  <li>{$t ? $t('help.pairs_op2') : ''}</li>
                  <li>{$t ? $t('help.pairs_op3') : ''}</li>
                  <li>{$t ? $t('help.pairs_op4') : ''}</li>
                </ul>
              </div>
            </div>

          {:else if activeHelpTab === "vaults"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>🗄️</span> {$t ? $t('help.vaults_h4') : ''}
              </h4>
              <p>{$t ? $t('help.vaults_p1') : ''}</p>
              
              <div class="p-3.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5 space-y-2">
                <p class="font-bold text-slate-900 dark:text-white">{$t ? $t('help.vaults_backup_title') : ''}</p>
                <p>{$t ? $t('help.vaults_backup_desc') : ''}</p>
              </div>
            </div>

          {:else if activeHelpTab === "watch"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>📋</span> {$t ? $t('help.watch_h4') : ''}
              </h4>
              <p>{$t ? $t('help.watch_p1') : ''}</p>
              
              <div class="space-y-2">
                <p><strong>{$t ? $t('help.watch_features_title') : ''}</strong></p>
                <ul class="list-disc list-inside space-y-1 pl-1">
                  <li>{$t ? $t('help.watch_feat1') : ''}</li>
                  <li>{$t ? $t('help.watch_feat2') : ''}</li>
                  <li>{$t ? $t('help.watch_feat3') : ''}</li>
                  <li>{$t ? $t('help.watch_feat4') : ''}</li>
                </ul>
              </div>
            </div>

          {:else if activeHelpTab === "config"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>⚙️</span> {$t ? $t('help.config_h4') : ''}
              </h4>
              <p>{$t ? $t('help.config_p1') : ''}</p>
              <ul class="list-disc list-inside space-y-1.5 pl-1 text-[11px]">
                <li>{$t ? $t('help.config_b1') : ''}</li>
                <li>{$t ? $t('help.config_b2') : ''}</li>
                <li>{$t ? $t('help.config_b3') : ''}</li>
                <li>{$t ? $t('help.config_b4') : ''}</li>
              </ul>
              <p class="text-[11px] text-slate-400">{$t ? $t('help.config_persist_note') : ''}</p>
            </div>

          {:else if activeHelpTab === "password_why"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-amber-600 dark:text-amber-400 flex items-center gap-2">
                <span>🔐</span> {$t ? $t('help.pwd_h4') : ''}
              </h4>
              <div class="p-3.5 bg-amber-500/10 border border-amber-500/30 rounded-xl space-y-2 text-slate-800 dark:text-slate-200">
                <p class="font-bold text-slate-900 dark:text-white">{$t ? $t('help.pwd_principle') : ''}</p>
                <p>{$t ? $t('help.pwd_p1') : ''}</p>
                <ul class="list-disc list-inside space-y-1.5 pl-1 text-[11px]">
                  <li>{$t ? $t('help.pwd_r1') : ''}</li>
                  <li>{$t ? $t('help.pwd_r2') : ''}</li>
                  <li>{$t ? $t('help.pwd_r3') : ''}</li>
                </ul>
              </div>
            </div>

          {:else if activeHelpTab === "logs"}
            <div class="space-y-3">
              <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                <span>🐞</span> {$t ? $t('help.logs_h4') : ''}
              </h4>
              <p>{$t ? $t('help.logs_p1') : ''}</p>
            </div>

          {:else if activeHelpTab === "shortcuts"}
            <div class="space-y-4">
              <div class="flex items-center justify-between pb-2 border-b border-slate-200 dark:border-white/10">
                <div>
                  <h4 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
                    <span>⌨️</span> {$t ? $t('help.shortcuts_h4') : ''}
                  </h4>
                  <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5">{$t ? $t('help.shortcuts_subtitle') : ''}</p>
                </div>
              </div>

              <div class="grid grid-cols-1 gap-2.5 text-xs font-mono">
                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_protect_restore') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Ctrl</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Enter</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_copy_result') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Ctrl</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Shift</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">C</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_toggle_dir') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Ctrl</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Shift</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">X</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_audit_text') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Ctrl</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Shift</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">A</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_clear_panels') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Ctrl</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Shift</kbd>
                    <span>+</span>
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">L</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_open_help') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">?</kbd>
                  </div>
                </div>

                <div class="flex items-center justify-between p-2.5 bg-slate-50 dark:bg-slate-950/70 rounded-xl border border-slate-200 dark:border-white/5">
                  <span class="font-sans text-slate-700 dark:text-slate-300">{$t ? $t('help.sc_close_modals') : ''}</span>
                  <div class="flex items-center gap-1">
                    <kbd class="px-2 py-1 bg-slate-200 dark:bg-slate-800 rounded font-bold border border-slate-300 dark:border-white/10 shadow-xs">Esc</kbd>
                  </div>
                </div>
              </div>
            </div>
          {/if}
        </div>

        <!-- Pie del modal de ayuda -->
        <div class="p-4 border-t border-slate-200 dark:border-white/10 flex items-center justify-end bg-slate-50 dark:bg-slate-950/60">
          <button
            on:click={closeHelp}
            class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-md shadow-primary-500/20"
          >
            {$t ? $t('help.btn_understood') : ''}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL DE CONFIRMACIÓN Y DETALLE DE ACCIÓN COMPLETADA -->
  {#if actionResultModal}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <button
        type="button"
        class="fixed inset-0 bg-slate-950/80 backdrop-blur-md w-full h-full cursor-default"
        on:click={() => (actionResultModal = null)}
        aria-label={$t ? $t('common.close') : ''}
      ></button>
      <div in:slide={{ duration: 200 }} class="relative z-10 bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-lg w-full p-6 flex flex-col shadow-2xl space-y-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl {actionResultModal.type === 'info' ? 'bg-indigo-500/10 border-indigo-500/20 text-indigo-500' : 'bg-emerald-500/10 border-emerald-500/20 text-emerald-500'} flex items-center justify-center text-xl shrink-0">
            {actionResultModal.type === 'info' ? 'ℹ️' : '✅'}
          </div>
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">{actionResultModal.title}</h3>
            <p class="text-xs text-slate-500 dark:text-slate-400">{actionResultModal.message}</p>
          </div>
        </div>

        {#if actionResultModal.details && actionResultModal.details.length > 0}
          <div class="p-3 bg-slate-50 dark:bg-slate-950/80 rounded-xl border border-slate-200 dark:border-white/5 space-y-2 text-xs font-mono">
            {#each actionResultModal.details as det}
              <div class="flex items-center justify-between gap-4 py-1 border-b border-slate-200/60 dark:border-white/5 last:border-b-0">
                <span class="text-slate-500 dark:text-slate-400 font-sans text-[11px]">{det.label}:</span>
                <span class="text-slate-900 dark:text-white font-bold truncate select-all text-right" title={det.value}>{det.value}</span>
              </div>
            {/each}
          </div>
        {/if}

        <div class="flex items-center justify-end gap-2 pt-2">
          {#if actionResultModal.canViewPairs}
            <button
              on:click={() => {
                actionResultModal = null;
                activeTab = "pairs";
                loadPairsForVault(vaultPath);
              }}
              class="px-4 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/10 dark:hover:bg-white/15 text-slate-800 dark:text-slate-200 text-xs font-bold rounded-xl transition flex items-center gap-1.5"
            >
              <span>🔍</span> {$t ? $t('modals.result_view_protected_tokens') : ''}
            </button>
          {/if}
          <button
            on:click={() => (actionResultModal = null)}
            class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-md shadow-primary-500/20"
          >
            {$t ? $t('common.accept') : ''}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL UNIFICADO DE PROCESAMIENTO DE ARCHIVO O CARPETA EN STUDIO -->
  {#if studioDropModal}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <button
        type="button"
        class="fixed inset-0 bg-slate-950/80 backdrop-blur-md w-full h-full cursor-default"
        on:click={cancelStudioDropModal}
        aria-label={$t ? $t('common.close') : ''}
      ></button>
      <div in:slide={{ duration: 200 }} class="relative z-10 bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-lg w-full p-6 flex flex-col shadow-2xl space-y-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl {studioDropModal.isReverse ? 'bg-amber-500/10 border-amber-500/20 text-amber-500' : 'bg-primary-500/10 border-primary-500/20 text-primary-500'} flex items-center justify-center text-xl shrink-0">
            {studioDropModal.isDir ? '📁' : '📄'}
          </div>
          <div class="min-w-0 flex-1">
            <h3 class="text-sm font-bold text-slate-900 dark:text-white truncate">
              {studioDropModal.isReverse ? ($t ? $t('modals.drop_restore') : '') : ($t ? $t('modals.drop_protect') : '')} {studioDropModal.isDir ? ($t ? $t('modals.drop_folder') : '') : ($t ? $t('modals.drop_file') : '')}: {studioDropModal.name}
            </h3>
            <p class="text-xs text-slate-500 dark:text-slate-400 truncate" title={studioDropModal.path}>{studioDropModal.path}</p>
          </div>
        </div>

        <p class="text-xs text-slate-600 dark:text-slate-300">
          {#if studioDropModal.isReverse}
            {$t ? $t('modals.drop_desc_restore') : ''}
          {:else}
            {$t ? $t('modals.drop_desc_protect') : ''}
          {/if}
        </p>

        <div class="p-3.5 bg-slate-50 dark:bg-slate-950/80 rounded-xl border border-slate-200 dark:border-white/5 space-y-3.5 text-xs">
          <!-- Opción Copia Separada y Sufijo -->
          <div class="space-y-2">
            <label class="flex items-center gap-2.5 cursor-pointer text-slate-700 dark:text-slate-300">
              <input type="checkbox" bind:checked={studioDropModal.copyMode} class="rounded accent-primary-500" />
              <div>
                <span class="font-semibold text-slate-900 dark:text-white">{$t ? $t('modals.drop_copy_mode_title') : ''}</span>
                <p class="text-[11px] text-slate-400">{$t ? $t('modals.drop_copy_mode_desc') : ''}</p>
              </div>
            </label>

            {#if studioDropModal.copyMode}
              <div class="pl-6 space-y-2 pt-1 border-l-2 border-primary-500/30 ml-2">
                <div class="flex items-center gap-2">
                  <label for="modal-suffix-input" class="text-[11px] font-semibold text-slate-600 dark:text-slate-400 shrink-0">{$t ? $t('modals.drop_suffix_label') : ''}</label>
                  <input
                    id="modal-suffix-input"
                    type="text"
                    bind:value={studioDropModal.suffix}
                    placeholder={studioDropModal.isReverse ? ".restored" : ".protected"}
                    class="bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1 text-slate-900 dark:text-slate-100 font-mono text-xs focus:ring-1 focus:ring-primary-500 focus:outline-none flex-1"
                  />
                </div>

                <div class="p-2 bg-primary-500/10 rounded-lg border border-primary-500/20 text-[11px] font-mono text-primary-700 dark:text-primary-300 flex items-center gap-1.5 truncate">
                  <span class="font-bold">{$t ? $t('modals.drop_preview_label') : ''}</span>
                  <span class="truncate" title={computeOutputPreview(studioDropModal)}>{computeOutputPreview(studioDropModal)}</span>
                </div>

                <label class="flex items-center gap-2 cursor-pointer text-slate-600 dark:text-slate-400 text-[11px]">
                  <input type="checkbox" bind:checked={studioDropModal.saveSuffixDefault} class="rounded accent-primary-500" />
                  <span>{$t ? $t('modals.drop_remember_suffix') : ''}</span>
                </label>
              </div>
            {:else}
              <div class="p-2 bg-amber-500/10 rounded-lg border border-amber-500/20 text-[11px] text-amber-700 dark:text-amber-300 flex items-center gap-1.5">
                <span>⚠️</span>
                <span>{$t ? $t('modals.drop_overwrite_warn') : ''}</span>
              </div>
            {/if}
          </div>

          <!-- Opción Cargas Codificadas en Archivo -->
          {#if !studioDropModal.isDir}
            <div class="pt-2 border-t border-slate-200/60 dark:border-white/5 space-y-1">
              <label for="modal-encoded-mode-select" class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300">
                {$t ? $t('modals.drop_encoded_label') : ''}
              </label>
              <select
                id="modal-encoded-mode-select"
                bind:value={studioDropModal.encodedMode}
                class="w-full bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1.5 text-xs text-slate-900 dark:text-slate-100"
              >
                <option value="reencode">{studioDropModal.isReverse ? ($t ? $t('modals.drop_encoded_restore_reencode') : '') : ($t ? $t('modals.drop_encoded_protect_reencode') : '')}</option>
                <option value="expand_clear">{$t ? $t('modals.drop_encoded_expand') : ''}</option>
                <option value="merge">{$t ? $t('config.encoded_opt_merge') : ''}</option>
                <option value="off">{$t ? $t('modals.drop_encoded_off') : ''}</option>
              </select>
            </div>
          {/if}

          <!-- Opción Guardar en Texto Plano Decodificado con otro nombre -->
          {#if !studioDropModal.isDir}
            <div class="pt-2 border-t border-slate-200/60 dark:border-white/5 space-y-2">
              <label class="flex items-center gap-2.5 cursor-pointer text-slate-700 dark:text-slate-300">
                <input type="checkbox" bind:checked={studioDropModal.savePlainCopy} class="rounded accent-amber-500" />
                <div>
                  <span class="font-semibold text-slate-900 dark:text-white">{$t ? $t('modals.drop_save_plain_title') : ''}</span>
                  <p class="text-[11px] text-slate-400">{$t ? $t('modals.drop_save_plain_desc') : ''}</p>
                </div>
              </label>

              {#if studioDropModal.savePlainCopy}
                <div class="pl-6 space-y-2 pt-1 border-l-2 border-amber-500/30 ml-2">
                  <div class="flex items-center gap-2">
                    <label for="modal-plain-suffix-input" class="text-[11px] font-semibold text-slate-600 dark:text-slate-400 shrink-0">{$t ? $t('modals.drop_plain_suffix_label') : ''}</label>
                    <input
                      id="modal-plain-suffix-input"
                      type="text"
                      bind:value={studioDropModal.plainSuffix}
                      placeholder=".plain"
                      class="bg-white dark:bg-slate-900 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1 text-slate-900 dark:text-slate-100 font-mono text-xs focus:ring-1 focus:ring-amber-500 focus:outline-none flex-1"
                    />
                  </div>
                  <div class="p-2 bg-amber-500/10 rounded-lg border border-amber-500/20 text-[11px] font-mono text-amber-700 dark:text-amber-300 flex items-center gap-1.5 truncate">
                    <span class="font-bold">{$t ? $t('modals.drop_preview_label') : ''}</span>
                    <span class="truncate" title={computePlainOutputPreview(studioDropModal)}>{computePlainOutputPreview(studioDropModal)}</span>
                  </div>
                </div>
              {/if}
            </div>
          {/if}

          <!-- Opción Proteger Nombre de Archivo -->
          {#if !studioDropModal.isReverse && !studioDropModal.isDir}
            <div class="pt-2 border-t border-slate-200/60 dark:border-white/5">
              <label class="flex items-center gap-2.5 cursor-pointer text-slate-700 dark:text-slate-300">
                <input type="checkbox" bind:checked={studioDropModal.protectFilename} class="rounded accent-primary-500" />
                <div>
                  <span class="font-semibold text-slate-900 dark:text-white">{$t ? $t('modals.drop_protect_filename_title') : ''}</span>
                  <p class="text-[11px] text-slate-400">{$t ? $t('modals.drop_protect_filename_desc') : ''}</p>
                </div>
              </label>
            </div>
          {/if}

          <!-- Opciones específicas de Directorio -->
          {#if studioDropModal.isDir}
            <div class="pt-2 border-t border-slate-200/60 dark:border-white/5">
              <label class="flex items-center gap-2.5 cursor-pointer text-slate-700 dark:text-slate-300">
                <input type="checkbox" bind:checked={studioDropModal.cleanCache} class="rounded accent-primary-500" />
                <div>
                  <span class="font-semibold text-slate-900 dark:text-white">{$t ? $t('modals.drop_clean_cache_title') : ''}</span>
                  <p class="text-[11px] text-slate-400">{$t ? $t('modals.drop_clean_cache_desc') : ''}</p>
                </div>
              </label>
            </div>
          {/if}

          <!-- Opción Markdown con Pandoc -->
          {#if hasPandoc}
            <div class="pt-2 border-t border-slate-200/60 dark:border-white/5">
              <label class="flex items-center gap-2.5 cursor-pointer text-slate-700 dark:text-slate-300">
                <input type="checkbox" bind:checked={studioDropModal.exportMarkdown} class="rounded accent-primary-500" />
                <div>
                  <span class="font-semibold text-slate-900 dark:text-white">{$t ? $t('modals.drop_markdown_title') : ''}</span>
                  <p class="text-[11px] text-slate-400">{$t ? $t('modals.drop_markdown_desc') : ''}</p>
                </div>
              </label>
            </div>
          {/if}
        </div>

        <div class="flex items-center justify-end gap-2 pt-2">
          <button
            on:click={cancelStudioDropModal}
            class="px-4 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs font-semibold rounded-xl transition"
          >
            {$t ? $t('common.cancel') : ''}
          </button>
          <button
            on:click={confirmStudioDropModal}
            class="px-5 py-2 {studioDropModal.isReverse ? 'bg-amber-500 hover:bg-amber-400' : 'bg-primary-600 hover:bg-primary-500'} text-slate-950 text-xs font-bold rounded-xl transition shadow-md flex items-center gap-1.5"
          >
            {#if studioDropModal.isReverse}
              <span>🔄</span>
              {$t ? $t('modals.drop_restore') : ''} {studioDropModal.isDir ? ($t ? $t('modals.drop_folder') : '') : ($t ? $t('modals.drop_file') : '')}
            {:else}
              <span>🛡️</span>
              {$t ? $t('modals.drop_protect') : ''} {studioDropModal.isDir ? ($t ? $t('modals.drop_folder') : '') : ($t ? $t('modals.drop_file') : '')}
            {/if}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL GESTIÓN DE URLs Y DOMINIOS EXCLUIDOS -->
  {#if showIgnoredDomainsModal}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-4">
      <div in:slide={{ duration: 200 }} class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl p-6 max-w-xl w-full shadow-2xl flex flex-col max-h-[85vh] space-y-4">
        <!-- Encabezado -->
        <div class="flex items-center justify-between border-b border-slate-200 dark:border-white/10 pb-3">
          <div class="flex items-center gap-2.5">
            <span class="text-xl">🌐</span>
            <div>
              <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.ignored_title') : ''}</h3>
              <p class="text-[11px] text-slate-500 dark:text-slate-400">
                {$t ? $t('modals.ignored_subtitle') : ''}
              </p>
            </div>
          </div>
          <button
            type="button"
            on:click={() => (showIgnoredDomainsModal = false)}
            class="text-slate-400 hover:text-slate-600 dark:hover:text-white text-sm px-2 py-1 rounded"
          >
            ✕
          </button>
        </div>

        <!-- Entrada para añadir nuevo dominio -->
        <form on:submit|preventDefault={addIgnoredDomain} class="flex gap-2">
          <input
            type="text"
            bind:value={newIgnoredDomainInput}
            placeholder={$t ? $t('modals.ignored_add_placeholder') : ''}
            class="flex-1 bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-slate-900 dark:text-white font-mono focus:ring-1 focus:ring-primary-500"
          />
          <button
            type="submit"
            class="px-4 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shrink-0 flex items-center gap-1"
          >
            <span>+</span> {$t ? $t('common.add') : ''}
          </button>
        </form>

        <!-- Filtro de búsqueda y contador -->
        <div class="flex items-center justify-between gap-3 text-xs">
          <div class="relative flex-1">
            <input
              type="text"
              bind:value={ignoredDomainSearch}
              placeholder={$t ? $t('modals.ignored_search_placeholder') : ''}
              class="w-full bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-white/10 rounded-lg px-2.5 py-1 text-xs text-slate-900 dark:text-white"
            />
          </div>
          <button
            type="button"
            on:click={resetToDefaultIgnoredDomains}
            class="text-[11px] text-slate-500 hover:text-primary-400 transition underline shrink-0"
            title={$t ? $t('modals.ignored_reset_tooltip') : ''}
          >
            {$t ? $t('modals.ignored_reset_btn') : ''}
          </button>
        </div>

        <!-- Lista scrollable de dominios -->
        <div class="flex-1 overflow-y-auto space-y-1.5 pr-1 min-h-[160px] max-h-[300px]">
          {#each ignoredDomainsList.filter(d => !ignoredDomainSearch || d.toLowerCase().includes(ignoredDomainSearch.toLowerCase())) as domain (domain)}
            <div class="flex items-center justify-between px-3 py-1.5 bg-slate-50 dark:bg-slate-950/60 rounded-lg border border-slate-200/60 dark:border-white/5 text-xs">
              <span class="font-mono text-slate-800 dark:text-slate-200 select-text">{domain}</span>
              <button
                type="button"
                on:click={() => removeIgnoredDomain(domain)}
                class="text-red-400 hover:text-red-500 dark:hover:text-red-300 text-xs px-1.5 py-0.5 rounded hover:bg-red-500/10 transition"
                title={$t ? $t('modals.ignored_remove_tooltip') : ''}
              >
                ✕
              </button>
            </div>
          {:else}
            <div class="text-center py-8 text-xs text-slate-400">
              {ignoredDomainSearch ? ($t ? $t('modals.ignored_no_matches') : '') : ($t ? $t('modals.ignored_empty') : '')}
            </div>
          {/each}
        </div>

        <!-- Pie y botones de confirmación -->
        <div class="flex items-center justify-between pt-3 border-t border-slate-200 dark:border-white/10">
          <span class="text-[11px] text-slate-500 dark:text-slate-400 font-mono">
            {ignoredDomainsList.length} {$t ? $t('modals.ignored_active_count') : ''}
          </span>
          <div class="flex items-center gap-2">
            <button
              type="button"
              on:click={() => (showIgnoredDomainsModal = false)}
              class="px-4 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-300 text-xs font-semibold rounded-xl transition"
            >
              {$t ? $t('common.cancel') : ''}
            </button>
            <button
              type="button"
              on:click={saveIgnoredDomains}
              class="px-5 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 text-xs font-bold rounded-xl transition shadow-md shadow-primary-500/20"
            >
              {$t ? $t('common.save_changes') : ''}
            </button>
          </div>
        </div>
      </div>
    </div>
  {/if}

  <!-- OVERLAY VISUAL DE ARRASTRE DE ARCHIVOS O CARPETAS (DRAG & DROP) -->
  {#if isDragging && allowDragDrop}
    <div class="fixed inset-0 bg-slate-950/80 backdrop-blur-md z-50 flex items-center justify-center p-8 pointer-events-none transition animate-in fade-in duration-200">
      {#if activeTab === "studio"}
        <!-- Overlay dividido de Studio: Texto claro (Proteger) y Texto protegido (Restaurar) -->
        <div class="w-full max-w-4xl grid grid-cols-1 md:grid-cols-2 gap-6 min-h-[360px]">
          <!-- Zona Izquierda: Texto claro (Proteger) -->
          <div class="rounded-3xl border-2 border-dashed p-8 flex flex-col items-center justify-center text-center gap-4 transition-all duration-150 {studioDragTarget === 'deobfuscated' ? 'border-primary-400 bg-primary-500/20 scale-[1.02] shadow-2xl ring-4 ring-primary-500/30' : 'border-slate-500/50 bg-slate-900/60 opacity-75'}">
            <div class="w-20 h-20 rounded-2xl bg-primary-500/10 border border-primary-500/30 flex items-center justify-center text-5xl animate-bounce">
              📥
            </div>
            <h3 class="text-xl font-extrabold text-white">
              {$t ? $t('modals.drag_clear_title') : ''}
            </h3>
            <div class="px-3 py-1 bg-primary-500 text-slate-950 text-xs font-black rounded-full uppercase tracking-wider">
              🛡️ {$t ? $t('modals.drag_clear_badge') : ''}
            </div>
            <p class="text-xs text-slate-300 max-w-xs">
              {$t ? $t('modals.drag_clear_desc') : ''}
            </p>
          </div>

          <!-- Zona Derecha: Texto protegido (Restaurar) -->
          <div class="rounded-3xl border-2 border-dashed p-8 flex flex-col items-center justify-center text-center gap-4 transition-all duration-150 {studioDragTarget === 'obfuscated' ? 'border-amber-400 bg-amber-500/20 scale-[1.02] shadow-2xl ring-4 ring-amber-500/30' : 'border-slate-500/50 bg-slate-900/60 opacity-75'}">
            <div class="w-20 h-20 rounded-2xl bg-amber-500/10 border border-amber-500/30 flex items-center justify-center text-5xl animate-bounce">
              📤
            </div>
            <h3 class="text-xl font-extrabold text-white">
              {$t ? $t('modals.drag_prot_title') : ''}
            </h3>
            <div class="px-3 py-1 bg-amber-400 text-slate-950 text-xs font-black rounded-full uppercase tracking-wider">
              🔄 {$t ? $t('modals.drag_prot_badge') : ''}
            </div>
            <p class="text-xs text-slate-300 max-w-xs">
              {$t ? $t('modals.drag_prot_desc') : ''}
            </p>
          </div>
        </div>
      {:else}
        <!-- Overlay del Escáner u otras vistas -->
        <div class="bg-white/90 dark:bg-slate-900/95 border-2 border-dashed border-primary-500 rounded-3xl p-10 flex flex-col items-center gap-4 shadow-2xl text-center max-w-md frosted-card pulse-glow">
          <div class="w-20 h-20 rounded-2xl bg-primary-500/10 border border-primary-500/30 flex items-center justify-center text-5xl animate-bounce">
            📂
          </div>
          <h3 class="text-base font-bold text-slate-900 dark:text-white">
            {$t ? $t('modals.drag_scan_title') : ''}
          </h3>
          <p class="text-xs text-slate-600 dark:text-slate-300">
            {$t ? $t('modals.drag_scan_desc') : ''}
          </p>
        </div>
      {/if}
    </div>
  {/if}

  <!-- MODAL DE HISTORIAL TEMPORAL DE SESIÓN (ALTA VISIBILIDAD & ZERO-KNOWLEDGE) -->
  {#if showSessionHistoryModal}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <button
        type="button"
        class="fixed inset-0 bg-slate-950/80 backdrop-blur-md w-full h-full cursor-default"
        on:click={() => (showSessionHistoryModal = false)}
        aria-label={$t ? $t('common.close') : ''}
      ></button>
      <div in:slide={{ duration: 200 }} class="relative z-10 bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-2xl w-full max-h-[85vh] flex flex-col shadow-2xl overflow-hidden">
        <!-- Cabecera -->
        <div class="p-4 border-b border-slate-200 dark:border-white/10 flex items-center justify-between bg-slate-50 dark:bg-slate-950/60">
          <div class="flex items-center gap-3">
            <div class="w-10 h-10 rounded-xl bg-primary-500/10 border border-primary-500/20 text-primary-500 flex items-center justify-center text-xl shrink-0">
              ⏱️
            </div>
            <div>
              <div class="flex items-center gap-2">
                <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.history_title') : ''}</h3>
                <span class="px-2 py-0.5 rounded text-[10px] font-semibold bg-emerald-500/10 text-emerald-600 dark:text-emerald-400 border border-emerald-500/20">
                  🔒 {$t ? $t('modals.history_ram_badge') : ''}
                </span>
              </div>
              <p class="text-xs text-slate-500 dark:text-slate-400">{$t ? $t('modals.history_subtitle') : ''}</p>
            </div>
          </div>
          <button
            on:click={() => (showSessionHistoryModal = false)}
            class="w-8 h-8 rounded-xl text-sm flex items-center justify-center text-slate-400 hover:text-slate-600 dark:hover:text-white hover:bg-black/5 dark:hover:bg-white/5 transition"
            title={$t ? $t('common.close') : ''}
          >
            ✕
          </button>
        </div>

        <!-- Lista de tarjetas de historial -->
        <div class="flex-1 overflow-auto p-4 space-y-3 smooth-scroll-tokens">
          {#if sessionHistory.length === 0}
            <div class="p-10 border-2 border-dashed border-slate-200 dark:border-white/10 rounded-2xl text-center space-y-2">
              <div class="text-3xl mb-2">📭</div>
              <h4 class="text-sm font-bold text-slate-700 dark:text-slate-300">{$t ? $t('modals.history_empty_title') : ''}</h4>
              <p class="text-xs text-slate-400 max-w-sm mx-auto">
                {$t ? $t('modals.history_empty_desc') : ''}
              </p>
            </div>
          {:else}
            {#each sessionHistory as item (item.id)}
              <div class="p-3.5 bg-slate-50 dark:bg-slate-950/70 border border-slate-200 dark:border-white/10 rounded-xl hover:border-primary-500/40 transition flex flex-col gap-2.5 shadow-sm">
                <div class="flex items-center justify-between flex-wrap gap-2">
                  <div class="flex items-center gap-2">
                    {#if item.actionType === 'obfuscate'}
                      <span class="px-2.5 py-1 rounded-lg text-xs font-bold bg-primary-500/20 text-primary-700 dark:text-primary-300 border border-primary-500/30 flex items-center gap-1">
                        <span>🛡️</span> {$t ? $t('modals.history_badge_protected') : ''}
                      </span>
                    {:else if item.actionType === 'deobfuscate'}
                      <span class="px-2.5 py-1 rounded-lg text-xs font-bold bg-indigo-500/20 text-indigo-700 dark:text-indigo-300 border border-indigo-500/30 flex items-center gap-1">
                        <span>🔄</span> {$t ? $t('modals.history_badge_restored') : ''}
                      </span>
                    {:else}
                      <span class="px-2.5 py-1 rounded-lg text-xs font-bold bg-amber-500/20 text-amber-700 dark:text-amber-300 border border-amber-500/30 flex items-center gap-1">
                        <span>🗑️</span> {$t ? $t('modals.history_badge_cleared') : ''}
                      </span>
                    {/if}
                    <span class="font-mono text-xs text-slate-700 dark:text-slate-300 font-semibold">{item.timestamp}</span>
                    <span class="text-[11px] text-slate-400">({formatRelativeTime(item.dateObj)})</span>
                  </div>

                  <div class="flex items-center gap-2">
                    {#if item.tokensCount > 0}
                      <span class="px-2 py-0.5 rounded text-[11px] font-mono font-medium bg-slate-200 dark:bg-white/10 text-slate-700 dark:text-slate-300">
                        {item.tokensCount} tokens
                      </span>
                    {/if}
                    <button
                      on:click={() => restoreHistoryItem(item)}
                      class="px-3.5 py-1.5 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold text-xs rounded-xl transition shadow-md shadow-primary-500/20 flex items-center gap-1"
                      title={$t ? $t('modals.history_load_tooltip') : ''}
                    >
                      <span>📥</span> {$t ? $t('modals.history_load_btn') : ''}
                    </button>
                  </div>
                </div>

                <!-- Extractos de texto contrastados -->
                <div class="grid grid-cols-1 md:grid-cols-2 gap-2 text-xs font-mono">
                  <div class="p-2 bg-white dark:bg-slate-900/90 rounded-lg border border-slate-200 dark:border-white/5 space-y-1">
                    <span class="text-[10px] uppercase font-bold text-slate-400 block">📥 {$t ? $t('studio.panel_clear') : ''}:</span>
                    <p class="text-slate-700 dark:text-slate-300 truncate select-all">{item.inputText || ($t ? $t('common.empty_parens') : '')}</p>
                  </div>
                  <div class="p-2 bg-white dark:bg-slate-900/90 rounded-lg border border-slate-200 dark:border-white/5 space-y-1">
                    <span class="text-[10px] uppercase font-bold text-slate-400 block">🛡️ {$t ? $t('studio.panel_protected') : ''}:</span>
                    <p class="text-primary-700 dark:text-primary-400 truncate select-all">{item.outputText || ($t ? $t('common.empty_parens') : '')}</p>
                  </div>
                </div>
              </div>
            {/each}
          {/if}
        </div>

        <!-- Pie del modal -->
        <div class="p-3 border-t border-slate-200 dark:border-white/10 flex items-center justify-between bg-slate-50 dark:bg-slate-950/60">
          <button
            on:click={() => {
              sessionHistory = [];
              statusMessage = $t ? $t('status.history_cleared') : '';
            }}
            disabled={sessionHistory.length === 0}
            class="px-3 py-1.5 text-xs text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 rounded-xl transition disabled:opacity-40"
          >
            🗑️ {$t ? $t('modals.history_clear_btn') : ''}
          </button>
          <button
            on:click={() => (showSessionHistoryModal = false)}
            class="px-5 py-1.5 bg-slate-200 dark:bg-white/10 hover:bg-slate-300 dark:hover:bg-white/20 text-slate-800 dark:text-slate-200 text-xs font-semibold rounded-xl transition"
          >
            {$t ? $t('common.close') : ''}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- MODAL DE REVISIÓN TRANSPARENTE Y ENVÍO DE APRENDIZAJE A GITHUB -->
  {#if showLearningReviewModal}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <button
        type="button"
        class="fixed inset-0 bg-slate-950/80 backdrop-blur-md w-full h-full cursor-default"
        on:click={() => (showLearningReviewModal = false)}
        aria-label={$t ? $t('common.close') : ''}
      ></button>
      <div in:slide={{ duration: 200 }} class="relative z-10 bg-white dark:bg-slate-900 border border-slate-200 dark:border-white/10 rounded-2xl max-w-3xl w-full max-h-[88vh] flex flex-col shadow-2xl overflow-hidden text-xs">
        <div class="p-4 border-b border-slate-200 dark:border-white/10 flex items-center justify-between bg-slate-50 dark:bg-slate-950/60">
          <div class="flex items-center gap-3">
            <div class="w-10 h-10 rounded-xl bg-primary-500/10 border border-primary-500/20 text-primary-500 flex items-center justify-center text-xl shrink-0">
              🧠
            </div>
            <div>
              <h3 class="text-sm font-bold text-slate-900 dark:text-white">{$t ? $t('modals.learning_title') : ''}</h3>
              <p class="text-[11px] text-slate-500 dark:text-slate-400">
                {$t ? $t('modals.learning_subtitle') : ''}
              </p>
            </div>
          </div>
          <button
            type="button"
            on:click={() => (showLearningReviewModal = false)}
            class="w-8 h-8 rounded-xl text-sm flex items-center justify-center text-slate-400 hover:text-slate-600 dark:hover:text-white hover:bg-black/5 dark:hover:bg-white/5 transition"
            title={$t ? $t('common.close') : ''}
          >
            ✕
          </button>
        </div>

        <div class="flex-1 overflow-y-auto p-4 space-y-4 smooth-scroll-tokens">
          <div class="p-3 rounded-xl bg-emerald-500/10 border border-emerald-500/25 text-slate-700 dark:text-slate-200 space-y-1">
            <p class="font-bold text-emerald-700 dark:text-emerald-400">🔒 {$t ? $t('modals.learning_privacy_title') : ''}</p>
            <p class="text-[11px]">
              {$t ? $t('modals.learning_privacy_desc') : ''}
            </p>
            {#if detectorLearningPath}
              <p class="text-[10px] font-mono text-slate-500 dark:text-slate-400 truncate" title={detectorLearningPath}>
                {$t ? $t('modals.learning_local_file') : ''} {detectorLearningPath}
              </p>
            {/if}
          </div>

          {#if !detectorLearningStore?.rules || detectorLearningStore.rules.length === 0}
            <div class="p-8 border-2 border-dashed border-slate-200 dark:border-white/10 rounded-2xl text-center space-y-1.5">
              <div class="text-2xl">✨</div>
              <p class="font-bold text-slate-700 dark:text-slate-300">{$t ? $t('modals.learning_empty_title') : ''}</p>
              <p class="text-[11px] text-slate-400 max-w-md mx-auto">
                {$t ? $t('modals.learning_empty_desc') : ''}
              </p>
            </div>
          {:else}
            <div>
              <div class="flex items-center justify-between mb-1.5">
                <span class="font-bold text-slate-700 dark:text-slate-300">
                  {$t ? $t('modals.learning_step1') : ''} ({selectedLearningSkeletons.length} / {detectorLearningStore.rules.length}):
                </span>
                <button
                  type="button"
                  on:click={handleClearAllLearning}
                  class="text-[11px] text-rose-600 dark:text-rose-400 hover:underline font-semibold"
                >
                  🗑️ {$t ? $t('modals.learning_reset_all') : ''}
                </button>
              </div>
              <div class="rounded-xl border border-slate-200 dark:border-white/10 overflow-hidden max-h-48 overflow-y-auto smooth-scroll-tokens">
                <table class="w-full text-left font-mono text-[11px]">
                  <thead class="bg-slate-100 dark:bg-slate-950 text-slate-600 dark:text-slate-400 sticky top-0 border-b border-slate-200 dark:border-white/10">
                    <tr>
                      <th class="p-2 w-10 text-center">{$t ? $t('modals.learning_col_inc') : ''}</th>
                      <th class="p-2">{$t ? $t('modals.learning_col_skeleton') : ''}</th>
                      <th class="p-2">{$t ? $t('modals.learning_col_pred_conf') : ''}</th>
                      <th class="p-2 w-24 text-center">{$t ? $t('modals.learning_col_count') : ''}</th>
                      <th class="p-2 w-12 text-center">{$t ? $t('modals.learning_col_remove') : ''}</th>
                    </tr>
                  </thead>
                  <tbody class="divide-y divide-slate-200 dark:divide-white/5">
                    {#each detectorLearningStore.rules as rule (rule.skeleton_compact)}
                      <tr class="hover:bg-black/5 dark:hover:bg-white/5">
                        <td class="p-2 text-center">
                          <input
                            type="checkbox"
                            value={rule.skeleton_compact}
                            bind:group={selectedLearningSkeletons}
                            class="rounded accent-primary-500 cursor-pointer"
                          />
                        </td>
                        <td class="p-2 text-slate-800 dark:text-slate-200">
                          <span class="font-bold">{rule.skeleton_compact}</span>
                          <span class="text-slate-400 ml-1">({rule.sample_skeleton})</span>
                        </td>
                        <td class="p-2 font-sans">
                          <span class="text-slate-500">{getFriendlyDetectorLabel(rule.auto_predicted)}</span>
                          <span class="mx-1 text-slate-400">➔</span>
                          <span class="font-bold {rule.was_correct ? 'text-emerald-600 dark:text-emerald-400' : 'text-amber-600 dark:text-amber-400'}">
                            {getFriendlyDetectorLabel(rule.user_confirmed)}
                          </span>
                        </td>
                        <td class="p-2 text-center text-slate-500">
                          {(rule.confirmations || 0) + (rule.corrections || 0)}
                        </td>
                        <td class="p-2 text-center">
                          <button
                            type="button"
                            on:click={() => handleDeleteLearningRule(rule.skeleton_compact)}
                            class="text-rose-500 hover:text-rose-600 px-1"
                            title={$t ? $t('modals.learning_delete_tooltip') : ''}
                          >
                            ✕
                          </button>
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            </div>

            <div>
              <span class="block font-bold text-slate-700 dark:text-slate-300 mb-1.5">
                {$t ? $t('modals.learning_step2') : ''}
              </span>
              <pre class="p-3 rounded-xl bg-slate-950 text-emerald-300 border border-slate-800 dark:border-white/10 font-mono text-[11px] max-h-48 overflow-auto select-all smooth-scroll-tokens">{previewShareableLearningJson}</pre>
            </div>
          {/if}
        </div>

        <div class="p-4 border-t border-slate-200 dark:border-white/10 bg-slate-50 dark:bg-slate-950/60 flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            on:click={() => (showLearningReviewModal = false)}
            class="px-4 py-2 bg-slate-200 dark:bg-white/10 hover:bg-slate-300 dark:hover:bg-white/20 text-slate-800 dark:text-slate-200 font-semibold rounded-xl transition"
          >
            {$t ? $t('common.close') : ''}
          </button>

          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={previewFilteredLearningObject.rules.length === 0}
              on:click={handleSaveLearningJsonFile}
              class="px-3.5 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-200 font-semibold rounded-xl border border-slate-300 dark:border-white/10 transition disabled:opacity-40"
            >
              💾 {$t ? $t('modals.learning_save_json') : ''}
            </button>
            <button
              type="button"
              disabled={previewFilteredLearningObject.rules.length === 0}
              on:click={handleCopyLearningJson}
              class="px-3.5 py-2 bg-slate-100 hover:bg-slate-200 dark:bg-white/5 dark:hover:bg-white/10 text-slate-700 dark:text-slate-200 font-semibold rounded-xl border border-slate-300 dark:border-white/10 transition disabled:opacity-40"
            >
              {learningCopiedFlash ? `✓ ${$t ? $t('common.success') : ''}` : `📋 ${$t ? $t('modals.learning_copy_json') : ''}`}
            </button>
            <button
              type="button"
              disabled={previewFilteredLearningObject.rules.length === 0}
              on:click={handleSubmitLearningToGitHub}
              class="px-4 py-2 bg-primary-600 hover:bg-primary-500 text-slate-950 font-bold rounded-xl shadow-md shadow-primary-500/20 transition disabled:opacity-40 flex items-center gap-1.5"
              title={$t ? $t('modals.learning_submit_tooltip') : ''}
            >
              <span>🚀</span>
              <span>{$t ? $t('modals.learning_submit_github') : ''}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  {/if}

  <!-- TOAST FLOTANTE GLOBAL DE CAPTURA DEL PORTAPAPELES (ESQUINA SUPERIOR DERECHA) -->
  {#if clipboardToast}
    <div
      in:slide={{ duration: 180 }}
      out:fade={{ duration: 150 }}
      class="fixed top-16 right-5 z-50 max-w-sm w-full p-3.5 bg-white/95 dark:bg-slate-900/95 backdrop-blur-md rounded-2xl border {clipboardToast.isDeobfuscate ? 'border-primary-500/40 shadow-primary-500/10' : 'border-indigo-500/40 shadow-indigo-500/10'} shadow-2xl flex items-center justify-between gap-3 text-xs"
    >
      <div class="flex items-center gap-2.5 min-w-0">
        <div class="w-8 h-8 rounded-xl {clipboardToast.isDeobfuscate ? 'bg-primary-500/15 text-primary-500' : 'bg-indigo-500/15 text-indigo-500'} flex items-center justify-center text-lg shrink-0">
          {clipboardToast.isDeobfuscate ? '🔄' : '⚡'}
        </div>
        <div class="min-w-0">
          <p class="font-bold text-slate-900 dark:text-white truncate">
            {clipboardToast.isDeobfuscate ? ($t ? $t('modals.clip_toast_restored') : '') : ($t ? $t('modals.clip_toast_protected') : '')}
          </p>
          <p class="text-[11px] text-slate-500 dark:text-slate-400 truncate">
            {clipboardToast.message}
          </p>
        </div>
      </div>
      <button
        type="button"
        on:click={() => (clipboardToast = null)}
        class="text-slate-400 hover:text-slate-600 dark:hover:text-white p-1 rounded-lg text-xs"
        title={$t ? $t('common.close') : ''}
      >
        ✕
      </button>
    </div>
  {/if}

  <ConfirmModal
    open={confirmState.open}
    title={confirmState.title}
    message={confirmState.message}
    danger={confirmState.danger}
    confirmLabel={$t ? $t('common.confirm') : 'OK'}
    cancelLabel={$t ? $t('common.cancel') : 'Cancel'}
    on:confirm={() => resolveConfirm(true)}
    on:cancel={() => resolveConfirm(false)}
  />

  <GlobalToast
    toast={globalToast}
    closeLabel={$t ? $t('common.close') : 'Close'}
    on:close={() => (globalToast = null)}
  />

</main>
