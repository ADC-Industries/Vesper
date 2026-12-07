// Config ▸ Output and the format dialog's decisions, pure (unit tested): the program sizes and
// frame rates the server takes (`TranseptFormat`), what a change does to a running engine, the
// compositor's note and the lock message from a refused change.

import type { TranseptFormat, TranseptFrameRate, TranseptResolution, TranseptStatus } from "$protocol";
import { formatText } from "./logic";

export interface SizeOption {
  value: TranseptResolution;
  name: string;
  px: string;
  note: string;
}

/** The program sizes (the server's `TranseptResolution`), with the design's notes. */
export const SIZES: SizeOption[] = [
  { value: "1280x720", name: "HD 720", px: "1280 × 720", note: "Light on the computer" },
  { value: "1920x1080", name: "HD 1080", px: "1920 × 1080", note: "Recommended" },
  { value: "2560x1440", name: "QHD 1440", px: "2560 × 1440", note: "" },
  { value: "3840x2160", name: "4K", px: "3840 × 2160", note: "Needs a strong graphics card" },
  { value: "1080x1920", name: "Vertical 1080", px: "1080 × 1920", note: "Phone-first streams" },
  { value: "1080x1080", name: "Square", px: "1080 × 1080", note: "Feed posts" },
];

/** Wider than tall: only a landscape program has a vertical version. */
export const landscape = (r: TranseptResolution): boolean => r !== "1080x1920" && r !== "1080x1080";

/** The picture's shape for the size icons and the preview: width and height in a 16 × 9 box's units. */
export function shapeOf(r: TranseptResolution): { w: number; h: number } {
  if (r === "1080x1920") return { w: 9, h: 16 };
  if (r === "1080x1080") return { w: 1, h: 1 };
  return { w: 16, h: 9 };
}

/** The frame rates (the server's `TranseptFrameRate`). */
export const FRAME_RATES: TranseptFrameRate[] = ["25", "29.97", "30", "50", "59.94", "60"];

/** Shown before the status is read (the server's default where it composites on the GPU). */
export const DEFAULT_FORMAT: TranseptFormat = { resolution: "1920x1080", fps: "30" };

export const sameFormat = (a: TranseptFormat | null | undefined, b: TranseptFormat | null | undefined): boolean =>
  !!a && !!b && a.resolution === b.resolution && a.fps === b.fps;

/** `HD 1080 · 29.97 fps` (`· plus a vertical version` while it's on and the program is landscape). */
export function formatSummary(f: TranseptFormat, vertical = false): string {
  const base = `${SIZES.find((s) => s.value === f.resolution)?.name ?? f.resolution} · ${f.fps} fps`;
  return vertical && landscape(f.resolution) ? `${base} · plus a vertical version` : base;
}

/** What saving `want` does: nothing (it's the format set), saved for the next start, or the engine restarted in it. */
export type FormatChange = "none" | "save" | "restart";

export function formatChange(status: Pick<TranseptStatus, "format" | "running" | "runningFormat"> | null, want: TranseptFormat): FormatChange {
  if (!status) return "none";
  // The server restarts a running engine whose format differs from the one wanted.
  const restarts = status.running && !!status.runningFormat && !sameFormat(status.runningFormat, want);
  if (restarts) return "restart";
  return sameFormat(status.format, want) ? "none" : "save";
}

/** The words the restart confirmation uses. */
export function restartText(want: TranseptFormat): string {
  return `The switcher engine restarts to change to ${formatText(want)}. Program, the stream and the recording blink for a few seconds, and the switcher's buttons wait until it's back.`;
}

/**
 * While the engine runs at another format than the one set (it is restarting into it, or a
 * restart failed): both, for people. Null while they agree or the engine is stopped.
 */
export function formatDiffers(status: Pick<TranseptStatus, "format" | "runningFormat"> | null): string | null {
  if (!status?.runningFormat || sameFormat(status.format, status.runningFormat)) return null;
  return `Set to ${formatText(status.format)}; the engine still runs at ${formatText(status.runningFormat)} until it restarts.`;
}

/** The compositor from the status: `gpu`, `cpu` with the engine's reason, or not known (the engine isn't running). */
export function compositorOf(compositor: string | undefined): { kind: "gpu" | "cpu" | "unknown"; reason: string | null } {
  const c = compositor?.trim() ?? "";
  if (!c) return { kind: "unknown", reason: null };
  const kind = /^gpu\b/i.test(c) ? "gpu" : /^cpu\b/i.test(c) ? "cpu" : "unknown";
  if (kind === "unknown") return { kind, reason: c };
  // `cpu (reason)`, `cpu: reason`, `cpu - reason`.
  const reason = c
    .slice(3)
    .replace(/^[\s:(\-–—]+/, "")
    .replace(/\)\s*$/, "")
    .trim();
  return { kind, reason: reason || null };
}

/** Heavy on the graphics card: 4K, or 1440p above 30 frames a second. */
export const heavyFormat = (f: TranseptFormat, vertical = false): boolean =>
  f.resolution === "3840x2160" || (f.resolution === "2560x1440" && Number(f.fps) > 30) || (vertical && landscape(f.resolution) && Number(f.fps) > 30);

/** What the processor keeps up with: 720p at up to 30 frames a second. */
const LIGHT = (f: TranseptFormat): boolean => f.resolution === "1280x720" && Number(f.fps) <= 30;

/** The design's GPU note under the frame rate: how the engine composites here and what `want` asks of it. */
export function gpuNote(compositor: string | undefined, want: TranseptFormat, vertical = false): { text: string; warn: boolean } {
  const c = compositorOf(compositor);
  if (c.kind === "cpu") {
    const why = c.reason ? ` (${c.reason})` : "";
    const base = `Transept composites on the processor on this computer${why}, not the graphics card.`;
    return LIGHT(want)
      ? { text: `${base} 720p at 30 suits it.`, warn: false }
      : { text: `${base} This size or frame rate may not keep up: 720p at 30 suits it best.`, warn: true };
  }
  if (c.kind === "gpu") {
    return heavyFormat(want, vertical)
      ? { text: "This uses a lot of the graphics card, which Transept shares with Vesper on this computer. Run a test service first.", warn: true }
      : { text: "Transept composites on the graphics card on this computer, with room left for Vesper.", warn: false };
  }
  return { text: "Whether Transept composites on the graphics card or the processor shows here once the engine runs.", warn: false };
}

/** A refused change's message for the lock banner (the server's words, capitalised, ending in a full stop). */
export function lockMessage(message: string): string {
  const m = message.trim();
  if (!m) return "The output can't change right now.";
  const s = m[0]!.toUpperCase() + m.slice(1);
  return /[.!?]$/.test(s) ? s : `${s}.`;
}
