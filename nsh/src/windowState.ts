// Persistent main-window placement helpers. Stored in NSH Storage under a
// versioned key; every restore is fitted against the displays that exist now
// so a window saved on an unplugged monitor falls back to the primary display.
import type { Bounds } from "nsh";
import type { Display, WindowPlacement } from "nsh/desktop";

export const WINDOW_STATE_KEY = "audiolink.nsh.window.main.v1";
export const DEFAULT_WINDOW_SIZE = { width: 1100, height: 720 };
export const MIN_WINDOW_SIZE = { width: 860, height: 600 };
// How much of the top-left (title bar) area must stay on a display.
const MIN_VISIBLE_WIDTH = 180;
const MIN_VISIBLE_HEIGHT = 40;

function finite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function normalizeBounds(raw: unknown): Bounds | null {
  if (!raw || typeof raw !== "object") return null;
  const value = raw as { origin?: { x?: unknown; y?: unknown }; size?: { width?: unknown; height?: unknown } };
  const x = value.origin?.x;
  const y = value.origin?.y;
  const width = value.size?.width;
  const height = value.size?.height;
  if (!finite(x) || !finite(y) || !finite(width) || !finite(height)) return null;
  if (width <= 0 || height <= 0) return null;
  return { origin: { x, y }, size: { width, height } };
}

export function parseSavedPlacement(raw: string | null): WindowPlacement | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as { mode?: unknown; bounds?: unknown };
    const bounds = normalizeBounds(parsed?.bounds);
    if (!bounds) return null;
    const mode = parsed?.mode === "maximized" || parsed?.mode === "fullScreen" ? parsed.mode : "normal";
    return { mode, bounds };
  } catch {
    return null;
  }
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function intersectsForTitleBar(bounds: Bounds, display: Display): boolean {
  const area = display.visibleBounds;
  const left = bounds.origin.x;
  const top = bounds.origin.y;
  const right = left + Math.min(bounds.size.width, MIN_VISIBLE_WIDTH);
  const bottom = top + Math.min(bounds.size.height, MIN_VISIBLE_HEIGHT);
  const areaRight = area.origin.x + area.size.width;
  const areaBottom = area.origin.y + area.size.height;
  return right > area.origin.x && left < areaRight && bottom > area.origin.y && top < areaBottom;
}

function insideDisplay(bounds: Bounds, display: Display): boolean {
  const area = display.visibleBounds;
  return (
    bounds.origin.x >= area.origin.x &&
    bounds.origin.y >= area.origin.y &&
    bounds.origin.x + bounds.size.width <= area.origin.x + area.size.width &&
    bounds.origin.y + bounds.size.height <= area.origin.y + area.size.height
  );
}

/**
 * Fits a saved placement onto today's displays:
 * - a placement still touching a display keeps its position and mode;
 * - a placement larger than the display it lands on is shrunk to fit;
 * - a placement on a disconnected/offscreen monitor is centered on the
 *   primary display at its saved size clamped to the visible area.
 */
export function fitPlacement(saved: WindowPlacement | null, displays: readonly Display[]): WindowPlacement | null {
  if (!saved) return null;
  const bounds = normalizeBounds(saved.bounds);
  if (!bounds) return null;
  const mode = saved.mode ?? "normal";
  if (displays.length === 0) {
    return { mode, bounds };
  }
  const primary = displays.find((display) => display.primary) ?? displays[0]!;
  const host = displays.find((display) => intersectsForTitleBar(bounds, display));
  if (host && insideDisplay(bounds, host)) {
    return { mode, bounds };
  }
  const target = host ?? primary;
  const area = target.visibleBounds;
  const maxWidth = Math.max(320, Math.floor(area.size.width));
  const maxHeight = Math.max(240, Math.floor(area.size.height));
  const minWidth = Math.min(MIN_WINDOW_SIZE.width, maxWidth);
  const minHeight = Math.min(MIN_WINDOW_SIZE.height, maxHeight);
  const width = clamp(bounds.size.width, minWidth, maxWidth);
  const height = clamp(bounds.size.height, minHeight, maxHeight);
  if (host) {
    // Still on a display: keep the top-left visible and shrink/clamp into the
    // work area so the title bar never ends up under a taskbar edge.
    const x = clamp(bounds.origin.x, area.origin.x, area.origin.x + area.size.width - width);
    const y = clamp(bounds.origin.y, area.origin.y, area.origin.y + area.size.height - height);
    return { mode, bounds: { origin: { x, y }, size: { width, height } } };
  }
  const x = Math.round(area.origin.x + Math.max(0, (area.size.width - width) / 2));
  const y = Math.round(area.origin.y + Math.max(0, (area.size.height - height) / 2));
  return { mode, bounds: { origin: { x, y }, size: { width, height } } };
}
