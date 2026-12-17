// The Switcher page's decisions, pure (unit tested): the keyboard (Space, Enter, 1–9, never
// while typing), the fade-to-black hold, the T-bar, the transition's words, the scenes' bus
// colours, the tiles' tally and the cameras' status lines.

import type { CameraStatus, SiteRole, SwitcherStatus, TranseptCameraEntry, TranseptInputEntry, TranseptScene, TranseptTransition, TranseptTransitionKind } from "$protocol";
import type { Status } from "@vesper/ui";

/** Operators and admins switch, move cameras and change the transition. */
export function canOperate(role: SiteRole): boolean {
  return role === "operator" || role === "admin";
}

// ---------------------------------------------------------------- keys

/** What a key press does on the Switcher page. */
export type KeyAction = { kind: "cut" } | { kind: "take" } | { kind: "preview"; index: number };

/** Where a key press happened (the parts of a `KeyboardEvent` that matter). */
export interface KeyContext {
  key: string;
  /** The focused element's tag (`INPUT`, `SELECT`, `TEXTAREA`, `BUTTON`, …). */
  tag: string;
  /** An `<input>`'s type. */
  type?: string;
  editable?: boolean;
  ctrl?: boolean;
  alt?: boolean;
  meta?: boolean;
  repeat?: boolean;
  /** A dialog is open. */
  inDialog?: boolean;
}

/** Input types where Space and Enter are not typing (a slider, a checkbox). */
const NOT_TEXT_INPUTS = new Set(["range", "checkbox", "radio", "button", "submit", "reset", "color"]);

/** The focus is in a field that takes text or choices: keys belong to it. */
export function isTyping(c: Pick<KeyContext, "tag" | "type" | "editable">): boolean {
  if (c.editable) return true;
  const tag = c.tag.toUpperCase();
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") return !NOT_TEXT_INPUTS.has((c.type ?? "text").toLowerCase());
  return false;
}

/**
 * The page's keys: Space cuts, Enter takes, 1–9 put scene N on preview. Never while a text
 * field or a select has the focus, a dialog is open or a modifier is held; a held key doesn't
 * repeat a cut or a take.
 */
export function keyAction(c: KeyContext): KeyAction | null {
  if (c.ctrl || c.alt || c.meta || c.inDialog || isTyping(c)) return null;
  if (c.key === " " || c.key === "Spacebar") return c.repeat ? null : { kind: "cut" };
  if (c.key === "Enter") return c.repeat ? null : { kind: "take" };
  if (/^[1-9]$/.test(c.key)) return { kind: "preview", index: Number(c.key) - 1 };
  return null;
}

// ---------------------------------------------------------------- fade to black hold

/** How long Fade to black is held before it goes (the owner's safety rule). */
export const FTB_HOLD_MS = 500;

/**
 * A press-and-hold: `press` starts it, `tick` says how far it is (0–1) and fires once when it
 * reaches the end, `release` before that cancels it.
 */
export class Hold {
  private started: number | null = null;
  private fired = false;

  constructor(readonly ms: number = FTB_HOLD_MS) {}

  get holding(): boolean {
    return this.started !== null && !this.fired;
  }

  press(now: number) {
    this.started = now;
    this.fired = false;
  }

  /** How far the hold is, and whether it completed on this tick (true once). */
  tick(now: number): { progress: number; fire: boolean } {
    if (this.started === null) return { progress: 0, fire: false };
    if (this.fired) return { progress: 1, fire: false };
    const progress = Math.min(1, Math.max(0, (now - this.started) / this.ms));
    if (progress >= 1) {
      this.fired = true;
      return { progress: 1, fire: true };
    }
    return { progress, fire: false };
  }

  /** Let go: true when it had already fired. */
  release(): boolean {
    const fired = this.fired;
    this.started = null;
    this.fired = false;
    return fired;
  }
}

// ---------------------------------------------------------------- T-bar

/** Where the T-bar goes when let go at `position`, as the server does it: from halfway on to its end, else back. */
export function tbarRelease(position: number): "complete" | "back" {
  return position >= 0.5 ? "complete" : "back";
}

/** At most one T-bar move per this many ms while dragging (the last one always goes). */
export const TBAR_SEND_MS = 40;

/**
 * Sends the newest value at most every `ms`: `push` sends at once when it may, else keeps the
 * value for `due()`; `flush` gives the kept value (on release).
 */
export class Throttle<T> {
  private last = -Infinity;
  private kept: { v: T } | null = null;

  constructor(readonly ms: number = TBAR_SEND_MS) {}

  /** The value to send now, or null (kept for later). */
  push(v: T, now: number): T | null {
    if (now - this.last >= this.ms) {
      this.last = now;
      this.kept = null;
      return v;
    }
    this.kept = { v };
    return null;
  }

  /** The kept value when its time has come. */
  due(now: number): T | null {
    if (!this.kept || now - this.last < this.ms) return null;
    const v = this.kept.v;
    this.kept = null;
    this.last = now;
    return v;
  }

  /** Drops what is kept (a release sends its own). */
  clear() {
    this.kept = null;
  }
}

/**
 * Sends T-bar moves one after another (each waits for the one before, so they can't arrive out
 * of order), the release last. A release at the end is skipped when the last move sent was
 * already the end: that move completed the transition, and letting go must not run another.
 */
export class TbarSender {
  private chain: Promise<void> = Promise.resolve();
  private lastSent: number | null = null;

  constructor(private readonly send: (position: number, release: boolean) => Promise<unknown>) {}

  /** Queues a move while the hand is on the bar. */
  move(v: number): Promise<void> {
    this.lastSent = v;
    return this.queue(v, false);
  }

  /** Queues the release (after every move queued before it); resolves when it is done. */
  release(v: number): Promise<void> {
    const done = this.lastSent !== null && this.lastSent >= 1 && v >= 1;
    this.lastSent = null;
    return done ? this.chain : this.queue(v, true);
  }

  private queue(v: number, release: boolean): Promise<void> {
    this.chain = this.chain.then(() => this.send(v, release)).then(
      () => undefined,
      () => undefined,
    );
    return this.chain;
  }
}

/** Whether a key let go on the focused T-bar ends a keyboard move (arrow keys only move it). */
export function tbarKeyEnds(key: string): boolean {
  return key === "Enter" || key === "Home" || key === "End";
}

/** The T-bar's position to show: the hand's while dragging, else the server's. */
export function tbarShown(dragging: number | null, sw: Pick<SwitcherStatus, "position"> | undefined): number {
  return dragging ?? sw?.position ?? 0;
}

// ---------------------------------------------------------------- transitions

/** The transition kinds offered as buttons (wipes share one, with their direction beside it). */
export type KindGroup = "cut" | "mix" | "fade" | "wipe" | "luma";

export const KIND_GROUPS: { value: KindGroup; label: string; title: string }[] = [
  { value: "cut", label: "Cut", title: "Take switches at once" },
  { value: "mix", label: "Mix", title: "Take dissolves preview into program" },
  { value: "fade", label: "Fade", title: "Take fades through black" },
  { value: "wipe", label: "Wipe", title: "Take wipes preview across program" },
  { value: "luma", label: "Luma", title: "Take wipes along a pattern input's picture (dark parts first)" },
];

export const WIPES: { value: TranseptTransitionKind; label: string }[] = [
  { value: "wipeLeft", label: "Left" },
  { value: "wipeRight", label: "Right" },
  { value: "wipeUp", label: "Up" },
  { value: "wipeDown", label: "Down" },
  { value: "wipeCircle", label: "Circle" },
];

export function kindGroup(k: TranseptTransitionKind): KindGroup {
  return k.startsWith("wipe") ? "wipe" : (k as KindGroup);
}

/** The kind a group button picks: a wipe keeps its direction (else wipes left). */
export function kindFor(group: KindGroup, current: TranseptTransitionKind): TranseptTransitionKind {
  if (group !== "wipe") return group;
  return current.startsWith("wipe") ? current : "wipeLeft";
}

/** The lengths offered (ms); the one set is added when it isn't one of them. */
export const DURATIONS_MS = [500, 1000, 2000, 3000];

export function durationText(ms: number): string {
  const s = ms / 1000;
  return `${Number.isInteger(s) ? s : s.toFixed(1).replace(/\.0$/, "")} s`;
}

export function durationOptions(current: number): { value: string; label: string }[] {
  const all = DURATIONS_MS.includes(current) ? DURATIONS_MS : [...DURATIONS_MS, current].sort((a, b) => a - b);
  return all.map((ms) => ({ value: String(ms), label: durationText(ms) }));
}

/** The Take button's second line: the transition it runs. */
export function takeDetail(t: TranseptTransition): string {
  if (t.kind === "cut") return "Cut";
  const name = t.kind === "mix" ? "Mix" : t.kind === "fade" ? "Fade" : t.kind === "luma" ? "Luma" : `Wipe ${WIPES.find((w) => w.value === t.kind)?.label.toLowerCase() ?? ""}`.trim();
  return `${name} · ${durationText(t.durationMs)}`;
}

/**
 * The luma wipe's pattern when Luma is picked: the one set, if it is still an input, else the
 * first still (a greyscale picture, usually), else the first input; null with no inputs.
 */
export function lumaPattern(current: string | undefined, inputs: readonly Pick<TranseptInputEntry, "id" | "source">[]): string | null {
  if (current && inputs.some((i) => i.id === current)) return current;
  return (inputs.find((i) => i.source.kind === "still") ?? inputs[0])?.id ?? null;
}

// ---------------------------------------------------------------- scenes

export type Bus = "program" | "preview" | "both" | null;

/** Which bus a scene is on. */
export function sceneBus(id: string, sw: Pick<SwitcherStatus, "program" | "preview"> | undefined): Bus {
  const pgm = sw?.program === id;
  const pv = sw?.preview === id;
  return pgm && pv ? "both" : pgm ? "program" : pv ? "preview" : null;
}

/** A tile's tally light: red on program (on air), green on preview, none. */
export type Tally = "program" | "preview" | null;

/**
 * The tally of a tile showing any of `ids` (a camera, an input, a scene; a camera's own scene
 * passes its camera too), from the engine's tally (`SwitcherStatus.tally`: shown there itself
 * or as a layer of the scene there). Program wins over preview.
 */
export function tallyOf(ids: readonly (string | null | undefined)[], sw: Pick<SwitcherStatus, "tally"> | undefined): Tally {
  const t = sw?.tally;
  if (!t) return null;
  const on = (list: readonly string[]) => ids.some((id) => !!id && list.includes(id));
  return on(t.program) ? "program" : on(t.preview) ? "preview" : null;
}

/** A scene tile's tally: the scene's own, or its camera's for a camera's scene. */
export function sceneTally(scene: Pick<TranseptScene, "id" | "camera">, sw: Pick<SwitcherStatus, "tally"> | undefined): Tally {
  return tallyOf([scene.id, scene.camera], sw);
}

/** A scene's name by ID ("None" when absent, "Unknown scene" when not in the list). */
export function sceneName(scenes: readonly TranseptScene[], id: string | undefined): string {
  if (!id) return "None";
  return scenes.find((s) => s.id === id)?.name ?? "Unknown scene";
}

/** The camera a scene shows (for now a scene's one layer). */
export function sceneCamera(scene: TranseptScene | undefined, cameras: readonly TranseptCameraEntry[]): TranseptCameraEntry | undefined {
  if (!scene) return undefined;
  const id = scene.camera ?? scene.layers.map((l) => (l.source.kind === "camera" ? l.source.camera : undefined)).find((c) => c);
  return cameras.find((c) => c.id === id);
}

// ---------------------------------------------------------------- cameras

/** Whether the app can move a camera (it has a control and the engine set it up). */
export function canMove(c: Pick<TranseptCameraEntry, "control" | "status">): boolean {
  return c.control.kind !== "none" && c.status.state !== "off" && c.status.state !== "noControl" && c.status.state !== "error";
}

const VISCA_ERRORS: Record<number, string> = {
  2: "syntax error",
  3: "command buffer full",
  4: "command cancelled",
  5: "no socket",
  65: "not executable now",
};

/** A camera's status: a dot and a short line, and the problem when there is one. */
export function cameraStatus(s: CameraStatus): { status: Status; text: string; detail: string | null } {
  const detail = s.lastError ?? (s.reply === "error" && s.replyError !== undefined ? `The camera refused the last command: ${VISCA_ERRORS[s.replyError] ?? `VISCA error ${s.replyError}`}` : null);
  if (s.movingTo !== undefined && s.state !== "unreachable") return { status: "warn", text: `Moving to preset ${s.movingTo}`, detail };
  switch (s.state) {
    case "online":
      return { status: "ok", text: s.lastPreset !== undefined ? `Online · at preset ${s.lastPreset}` : "Online", detail };
    case "idle":
      return { status: "ok", text: "Ready", detail };
    case "unreachable":
      return { status: "error", text: "Unreachable", detail };
    case "error":
      return { status: "error", text: "Can't be moved", detail };
    case "noControl":
      return { status: "off", text: "Not moved from here", detail };
    default:
      return { status: "off", text: "Off", detail };
  }
}

/** A preset's label ("Preset 3" when it has no name). */
export function presetLabel(p: { number: number; name: string }): string {
  return p.name.trim() || `Preset ${p.number}`;
}

/** The pan pad's buttons, left to right, top to bottom (the middle one is Home). */
export const PAD: { pan: number; tilt: number; label: string; glyph: string }[] = [
  { pan: -1, tilt: 1, label: "Up and left", glyph: "↖" },
  { pan: 0, tilt: 1, label: "Up", glyph: "↑" },
  { pan: 1, tilt: 1, label: "Up and right", glyph: "↗" },
  { pan: -1, tilt: 0, label: "Left", glyph: "←" },
  { pan: 0, tilt: 0, label: "Home", glyph: "⌂" },
  { pan: 1, tilt: 0, label: "Right", glyph: "→" },
  { pan: -1, tilt: -1, label: "Down and left", glyph: "↙" },
  { pan: 0, tilt: -1, label: "Down", glyph: "↓" },
  { pan: 1, tilt: -1, label: "Down and right", glyph: "↘" },
];

/** The speed slider's 1–10 as the API's 0–1. */
export function speedValue(step: number): number {
  return Math.min(10, Math.max(1, Math.round(step))) / 10;
}

/** A long press on a preset (store or rename) after this many ms. */
export const PRESET_LONG_PRESS_MS = 600;
