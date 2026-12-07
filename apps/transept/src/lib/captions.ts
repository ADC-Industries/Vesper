// Captions' decisions, pure (unit tested): what the Switcher's captions control and the Program
// panel's overlay show, and Config ▸ Captions' choices and checks (the server checks again).

import type { SiteRole, TranseptCaptions, TranseptCaptionsMode, TranseptCaptionsSource, TranseptCaptionsStatus } from "$protocol";

/** As the server's limits (crates/protocol/src/transept_captions.rs). */
export const CAPTION_LINES_MAX = 3;
export const CAPTION_CLEAR_MAX_S = 60;
export const CAPTION_TEXT_MAX = 200;

export const DEFAULT_CAPTIONS: TranseptCaptions = { mode: "off", source: "vesper", lines: 2, clearAfterS: 6 };

export const MODES: { value: TranseptCaptionsMode; label: string; hint: string }[] = [
  { value: "off", label: "Off", hint: "Captions aren't used: operators can't turn them on." },
  { value: "closed", label: "Closed captions", hint: "In the stream's and the recordings' video as CC (CEA-608), which viewers turn on in YouTube or their player." },
  { value: "picture", label: "In the picture", hint: "Drawn on program as a band at the bottom, over every scene: everyone watching sees them." },
  { value: "both", label: "Both", hint: "Closed captions and the band in the picture." },
];

export const SOURCES: { value: TranseptCaptionsSource; label: string; hint: string }[] = [
  { value: "vesper", label: "Vesper's live captions", hint: "The same transcription Vesper's screens show (its final lines). Operators can still type a line." },
  { value: "manual", label: "Typed by an operator", hint: "Only lines typed on the Switcher page." },
];

/** Closed captions go into the video. */
export const isClosed = (m: TranseptCaptionsMode) => m === "closed" || m === "both";
/** Captions are drawn in the picture. */
export const isPicture = (m: TranseptCaptionsMode) => m === "picture" || m === "both";

/** Operators and admins turn captions on and off and type lines. */
export const canRunCaptions = (role: SiteRole | null | undefined) => role === "operator" || role === "admin";

/** The Switcher's control: what it says and whether it can be used. */
export function captionsControl(c: TranseptCaptionsStatus | undefined, running: boolean, role: SiteRole | null | undefined) {
  if (!c) return { shown: false, setUp: false, canToggle: false, canType: false, where: "", line: "" };
  const setUp = c.settings.mode !== "off";
  const may = canRunCaptions(role);
  const where = !setUp ? "Not set up" : c.settings.mode === "both" ? "CC + picture" : c.settings.mode === "closed" ? "CC" : "Picture";
  return {
    shown: true,
    setUp,
    canToggle: may && setUp,
    canType: may && setUp && c.on && running,
    where,
    line: c.lines[c.lines.length - 1] ?? c.lastLine ?? "",
  };
}

/**
 * The lines the Program panel draws over its video: only closed captions (the band in the
 * picture is already in program's video), while they are on and something is on.
 */
export function programOverlay(c: TranseptCaptionsStatus | undefined): string[] {
  if (!c || !c.on || !isClosed(c.settings.mode) || isPicture(c.settings.mode)) return [];
  return c.lines.length ? c.lines.slice(-2) : [];
}

/** The Program panel's heading note ("CC on"), empty while captions are off. */
export function programNote(c: TranseptCaptionsStatus | undefined): string {
  if (!c || !c.on || c.settings.mode === "off") return "";
  return c.settings.mode === "picture" ? "Captions on" : "CC on";
}

/** A typed line as the server takes it: spaces collapsed; null when it would be refused. */
export function cleanLine(text: string): string | null {
  const t = text.split(/\s+/).filter(Boolean).join(" ");
  // eslint-disable-next-line no-control-regex
  if (!t || [...t].length > CAPTION_TEXT_MAX || /[\u0000-\u001f\u007f-\u009f]/.test(t)) return null;
  return t;
}

/** The setup's field errors, as the server words them. */
export function setupErrors(c: TranseptCaptions): Partial<Record<"lines" | "clearAfterS", string>> {
  const e: Partial<Record<"lines" | "clearAfterS", string>> = {};
  if (!Number.isInteger(c.lines) || c.lines < 1 || c.lines > CAPTION_LINES_MAX) e.lines = `1–${CAPTION_LINES_MAX} lines`;
  if (!Number.isInteger(c.clearAfterS) || c.clearAfterS < 0 || c.clearAfterS > CAPTION_CLEAR_MAX_S) e.clearAfterS = `0–${CAPTION_CLEAR_MAX_S} seconds (0: never)`;
  return e;
}

/** The setup differs from the one kept. */
export function setupChanged(a: TranseptCaptions, b: TranseptCaptions): boolean {
  return a.mode !== b.mode || a.source !== b.source || a.lines !== b.lines || a.clearAfterS !== b.clearAfterS;
}

/** "Clear after 6 s of quiet", "Never cleared". */
export function clearText(s: number): string {
  return s === 0 ? "Never cleared" : `Cleared after ${s} s of quiet`;
}
