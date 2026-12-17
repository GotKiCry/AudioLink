// Pure formatting helpers for real core readings. Missing readings render as
// an em dash instead of a fabricated number.

export function msFromUs(us: number): string {
  if (!Number.isFinite(us) || us <= 0) return "—";
  const ms = us / 1000;
  if (ms >= 100) return `${ms.toFixed(0)} ms`;
  if (ms >= 10) return `${ms.toFixed(1)} ms`;
  return `${ms.toFixed(2)} ms`;
}

export function percentFromX100(x100: number): string {
  if (!Number.isFinite(x100) || x100 < 0) return "—";
  return `${(x100 / 100).toFixed(2)}%`;
}

export function kbpsFromBps(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "—";
  return `${Math.round(bps / 1000)} kbps`;
}

export function formatFrames(frames: number): string {
  if (!Number.isFinite(frames) || frames <= 0) return "0";
  if (frames >= 1_000_000) return `${(frames / 1_000_000).toFixed(2)}M`;
  if (frames >= 1_000) return `${(frames / 1_000).toFixed(1)}k`;
  return `${Math.round(frames)}`;
}

export function formatSeconds(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "0.0";
  return `${(ms / 1000).toFixed(1)}`;
}

/** Maps a linear sample peak to a visible ribbon amplitude (0..1). */
export function ribbonLevel(peak: number): number {
  if (!Number.isFinite(peak) || peak <= 0.0005) return 0;
  return Math.min(1, Math.sqrt(peak) * 1.35);
}
