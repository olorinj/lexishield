// Cached TextEncoder & gutter line-number generator to avoid per-keystroke allocations

const sharedTextEncoder = new TextEncoder();

export function countLines(text) {
  if (!text) return 1;
  let count = 1;
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10) count++;
  }
  return count;
}

export function formatByteSizeKB(text) {
  if (!text) return "0.0 KB";
  return (sharedTextEncoder.encode(text).length / 1024).toFixed(1) + " KB";
}

let cachedGutterLines = 0;
let cachedGutterText = "1";

export function buildGutterText(lineCount) {
  const clamped = Math.min(Math.max(1, lineCount), 5000);
  if (clamped === cachedGutterLines) {
    return cachedGutterText;
  }
  const parts = new Array(clamped);
  for (let i = 0; i < clamped; i++) {
    parts[i] = i + 1;
  }
  cachedGutterLines = clamped;
  cachedGutterText = parts.join("\n");
  return cachedGutterText;
}

export function detectInputFormat(inputText, selectedFormat, plainLabel = "PLAIN TEXT") {
  if (selectedFormat && selectedFormat !== "auto") return selectedFormat.toUpperCase();
  const trimmed = inputText ? inputText.trim() : "";
  if (!trimmed) return "AUTO";
  if (inputText.includes("\x01") || inputText.includes("\x02") || inputText.includes("\x03")) {
    return "SAP IDOC";
  }
  if (
    trimmed.startsWith("{") &&
    (trimmed.includes('"wazuh"') || trimmed.includes('"rule"') || trimmed.includes('"agent"'))
  ) {
    return "JSON WAZUH";
  }
  if (trimmed.startsWith("{") || trimmed.startsWith("[")) return "JSON";
  if (trimmed.startsWith("<") && trimmed.endsWith(">")) return "XML / HTML";
  if (
    /^(?:\w{3}\s+\d+|\d{4}-\d{2}-\d{2})/.test(trimmed) ||
    trimmed.includes("INFO") ||
    trimmed.includes("ERROR") ||
    trimmed.includes("WARN")
  ) {
    return "LOG / SYSLOG";
  }
  return plainLabel;
}

