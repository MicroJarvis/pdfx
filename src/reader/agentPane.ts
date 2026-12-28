export const DEFAULT_AGENT_PANE_WIDTH = 390;
export const MIN_AGENT_PANE_WIDTH = 280;
export const MIN_PDF_PANE_WIDTH = 320;
const MIN_TRANSLATION_PANE_WIDTH = 200;
export const MAX_AGENT_PANE_FRACTION = 0.65;
export const AGENT_PANE_RESIZER_WIDTH = 9;

const STORAGE_KEY = "pdfx.agent-pane.width.v1";
const MAX_PERSISTED_AGENT_WIDTH = 8192;

function finitePositive(value: number | undefined, fallback: number) {
  return Number.isFinite(value) && (value ?? 0) > 0 ? value as number : fallback;
}

export function maxAgentPaneWidth(workspaceWidth: number, comparing = false) {
  const total = finitePositive(workspaceWidth, MIN_AGENT_PANE_WIDTH + MIN_PDF_PANE_WIDTH + AGENT_PANE_RESIZER_WIDTH);
  const reserved = AGENT_PANE_RESIZER_WIDTH + MIN_PDF_PANE_WIDTH + (comparing ? MIN_TRANSLATION_PANE_WIDTH : 0);
  return Math.max(0, Math.min(total - reserved, total * MAX_AGENT_PANE_FRACTION));
}

export function clampAgentPaneWidth(value: number, workspaceWidth: number, comparing = false) {
  const available = finitePositive(workspaceWidth, MIN_AGENT_PANE_WIDTH + MIN_PDF_PANE_WIDTH);
  const maximum = maxAgentPaneWidth(available, comparing);
  const minimum = Math.min(MIN_AGENT_PANE_WIDTH, maximum);
  const requested = Number.isFinite(value) ? value : DEFAULT_AGENT_PANE_WIDTH;
  return Math.min(maximum, Math.max(minimum, requested));
}

function localStorageOrUndefined() {
  try {
    return typeof localStorage === "undefined" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

export function loadAgentPaneWidth(storage = localStorageOrUndefined()) {
  if (!storage) return DEFAULT_AGENT_PANE_WIDTH;
  try {
    const raw = JSON.parse(storage.getItem(STORAGE_KEY) ?? "null") as { version?: unknown; width?: unknown } | null;
    if (raw?.version !== 1 || typeof raw.width !== "number" || !Number.isFinite(raw.width) || raw.width <= 0 || raw.width > MAX_PERSISTED_AGENT_WIDTH) {
      return DEFAULT_AGENT_PANE_WIDTH;
    }
    return raw.width;
  } catch {
    return DEFAULT_AGENT_PANE_WIDTH;
  }
}

export function saveAgentPaneWidth(width: number, storage = localStorageOrUndefined()) {
  if (!storage) return;
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify({ version: 1, width: Math.round(width) }));
  } catch {
    // Layout persistence is best effort and must not affect document reading.
  }
}

export function resetAgentPaneWidth(workspaceWidth: number, comparing = false) {
  return clampAgentPaneWidth(DEFAULT_AGENT_PANE_WIDTH, workspaceWidth, comparing);
}
