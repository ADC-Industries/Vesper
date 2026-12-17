// Settings ▸ Controllers' switcher actions, pure (unit tested): what a Stream Deck key or a MIDI
// pad does in Transept (preview an input, cut, auto, fade to black, a camera preset, going live,
// recording, captions, a global layer), what it is called, the request it makes now, which ones
// need a hold (the fade-to-black rule), and what each key shows (tally on the preview and program
// keys, the live and recording state). The mapping model itself (decks, pages, MIDI learning) is
// `@vesper/client/controllers`, shared with Oriel.

import type { SwitcherStatus, TranseptDestination, TranseptStatus, TranseptStreamsStatus } from "$protocol";
import * as core from "@vesper/client/controllers";
import { FLASH_COLORS, pageLabel, type DeckInfo, type FlashColor, type Highlight, type KeyFace } from "@vesper/client/controllers";
import { liveIds, toGoLive } from "./streams";
import { FTB_HOLD_MS, presetLabel, sceneCamera, sceneTally, takeDetail } from "./switcher";

// ---- actions ----------------------------------------------------------------------------------

export type OnOff = "on" | "off" | "toggle";
export type StartStop = "start" | "stop" | "toggle";

/** What a key, pad or message does. */
export type TranseptAction =
  /** The Nth scene on preview (0-based: what the keyboard's 1–9 do). */
  | { type: "previewInput"; index: number }
  /** A scene on preview, by its ID. */
  | { type: "scenePreview"; scene: string }
  | { type: "cut" }
  /** Take: the transition set (Auto). */
  | { type: "auto" }
  /** Fade to black, or up from it (held ~0.5 s). */
  | { type: "ftb" }
  /** A camera's preset (`camera` null: the camera of the scene on preview). */
  | { type: "preset"; camera: string | null; number: number }
  /** Go live (the destinations ticked for Go live) or stop every stream (held ~0.5 s). */
  | { type: "live"; op: StartStop }
  | { type: "record"; op: StartStop }
  | { type: "captions"; op: OnOff }
  /** A global layer shown or hidden in every scene. */
  | { type: "globalLayer"; id: number; op: OnOff }
  /** Stream Deck pages (a deck key only). */
  | { type: "page"; op: "next" | "prev" | "go"; page?: number };

export type ActionType = TranseptAction["type"];

/** The action kinds offered, in the editor's order (`deck`: Stream Deck keys only). */
export const ACTION_KINDS: { type: ActionType; label: string; deck?: boolean }[] = [
  { type: "previewInput", label: "Preview input N" },
  { type: "scenePreview", label: "Scene to preview" },
  { type: "cut", label: "Cut" },
  { type: "auto", label: "Auto (take)" },
  { type: "ftb", label: "Fade to black" },
  { type: "preset", label: "Camera preset" },
  { type: "live", label: "Go live / stop" },
  { type: "record", label: "Record start / stop" },
  { type: "captions", label: "Captions on / off" },
  { type: "globalLayer", label: "Global layer on / off" },
  { type: "page", label: "Stream Deck page", deck: true },
];

const ACTION_TYPES = new Set<string>(ACTION_KINDS.map((k) => k.type));

/** How long a held action (fade to black, going live or stopping, stopping a recording) is held
 *  before it goes: the Switcher's fade-to-black rule. */
export const HOLD_MS = FTB_HOLD_MS;

/** The action goes only after the key or pad is held `HOLD_MS` (letting go before cancels it):
 *  fade to black, going live and stopping the stream, stopping a recording. */
export function needsHold(a: TranseptAction): boolean {
  if (a.type === "ftb" || a.type === "live") return true;
  return a.type === "record" && a.op !== "start";
}

/** What the switcher is now, for labels, keys and requests. */
export interface World {
  status: TranseptStatus | null;
  streams: TranseptStreamsStatus | null;
  destinations: readonly TranseptDestination[];
}

export const NO_WORLD: World = { status: null, streams: null, destinations: [] };

/** A new action of `type` with its first choices filled in. */
export function newAction(type: ActionType, w: World): TranseptAction {
  const st = w.status;
  switch (type) {
    case "previewInput":
      return { type, index: 0 };
    case "scenePreview":
      return { type, scene: st?.scenes[0]?.id ?? "" };
    case "preset":
      return { type, camera: null, number: 1 };
    case "live":
    case "record":
      return { type, op: "toggle" };
    case "captions":
      return { type, op: "toggle" };
    case "globalLayer":
      return { type, id: st?.globalLayers[0]?.id ?? 0, op: "toggle" };
    case "page":
      return { type, op: "next" };
    default:
      return { type } as TranseptAction;
  }
}

// ---- names ----------------------------------------------------------------------------------------

function sceneOf(a: TranseptAction, st: TranseptStatus | null) {
  if (a.type === "previewInput") return st?.scenes[a.index];
  if (a.type === "scenePreview") return st?.scenes.find((s) => s.id === a.scene);
  return undefined;
}

function cameraOf(a: Extract<TranseptAction, { type: "preset" }>, st: TranseptStatus | null) {
  if (!st) return undefined;
  if (a.camera) return st.cameras.find((c) => c.id === a.camera);
  const pv = st.scenes.find((s) => s.id === st.switcher?.preview);
  return sceneCamera(pv, st.cameras);
}

function layerName(l: { id?: number; name?: string } | undefined, id: number): string {
  return l?.name?.trim() || `Layer ${id}`;
}

/** What an action is called on a key and in the lists. */
export function actionLabel(a: TranseptAction, w: World): string {
  const st = w.status;
  switch (a.type) {
    case "previewInput":
      return sceneOf(a, st)?.name ?? `Input ${a.index + 1}`;
    case "scenePreview":
      return sceneOf(a, st)?.name ?? "Scene";
    case "cut":
      return "Cut";
    case "auto":
      return "Auto";
    case "ftb":
      return "FTB";
    case "preset": {
      const cam = cameraOf(a, st);
      const p = cam?.presets.find((x) => x.number === a.number);
      return p ? presetLabel(p) : `Preset ${a.number}`;
    }
    case "live":
      return a.op === "stop" ? "Stop Stream" : a.op === "start" ? "Go Live" : liveIds(w.streams).size ? "Stop Stream" : "Go Live";
    case "record":
      return a.op === "stop" || (a.op === "toggle" && w.streams?.recording) ? "Stop Rec" : "Record";
    case "captions":
      return a.op === "on" ? "Captions On" : a.op === "off" ? "Captions Off" : "Captions";
    case "globalLayer": {
      const name = layerName(st?.globalLayers.find((l) => l.id === a.id), a.id);
      return a.op === "on" ? `Show ${name}` : a.op === "off" ? `Hide ${name}` : name;
    }
    case "page":
      return pageLabel(a);
  }
}

/** The scene, camera or layer an action names is missing (removed). */
export function actionMissing(a: TranseptAction, w: World): boolean {
  const st = w.status;
  if (!st) return false;
  if (a.type === "scenePreview") return !st.scenes.some((s) => s.id === a.scene);
  if (a.type === "preset") return !!a.camera && !st.cameras.some((c) => c.id === a.camera);
  if (a.type === "globalLayer") return !st.globalLayers.some((l) => l.id === a.id);
  return false;
}

// ---- the mappings (Transept's actions in the shared model) ----------------------------------------

export type Binding = core.Binding<TranseptAction>;
export type MidiBinding = core.MidiBinding<TranseptAction>;
export type ControllersConfig = core.ControllersConfig<TranseptAction>;

export function emptyConfig(): ControllersConfig {
  return core.emptyConfig<TranseptAction>();
}

/** A saved or imported configuration, checked; null when it isn't a controllers file at all. */
export function readConfig(text: string | null): ControllersConfig | null {
  return core.readConfig<TranseptAction>(text, ACTION_TYPES);
}

/** The Press flash setting's explanation. */
export function flashHint(snap: core.PluggedIn): string {
  return core.flashHint(snap, "cut, auto, a camera preset…");
}

// ---- running an action ----------------------------------------------------------------------------

/** The request an action makes now. */
export type Request =
  | { kind: "preview"; scene: string }
  | { kind: "cut" }
  | { kind: "take" }
  | { kind: "ftb"; on: boolean }
  | { kind: "preset"; camera: string; number: number }
  | { kind: "goLive"; destinations: string[] }
  | { kind: "stopLive" }
  | { kind: "record"; on: boolean }
  | { kind: "captions"; on: boolean }
  | { kind: "globalLayer"; id: number; on: boolean };

/** What an action does now (null: nothing to do, with the reason when there is one to show:
 *  no such scene, nothing ticked for Go live…). */
export function requestFor(a: TranseptAction, w: World): Request | { none: string | null } {
  const st = w.status;
  const sw = st?.switcher;
  switch (a.type) {
    case "previewInput":
    case "scenePreview": {
      const s = sceneOf(a, st);
      return s ? { kind: "preview", scene: s.id } : { none: a.type === "previewInput" ? `There is no input ${a.index + 1}` : "That scene was removed" };
    }
    case "cut":
      return { kind: "cut" };
    case "auto":
      return { kind: "take" };
    case "ftb":
      return { kind: "ftb", on: !sw?.ftb };
    case "preset": {
      const cam = cameraOf(a, st);
      return cam ? { kind: "preset", camera: cam.id, number: a.number } : { none: a.camera ? "That camera was removed" : "The scene on preview shows no camera" };
    }
    case "live": {
      const live = liveIds(w.streams).size > 0;
      const stop = a.op === "stop" || (a.op === "toggle" && live);
      if (stop) return live ? { kind: "stopLive" } : { none: null };
      const ticked = new Set(w.destinations.filter((d) => d.selected).map((d) => d.id));
      const go = toGoLive([...w.destinations], ticked, w.streams);
      if (go.length) return { kind: "goLive", destinations: go };
      return { none: live ? null : "No destination is ticked for Go live" };
    }
    case "record": {
      const on = a.op === "start" || (a.op === "toggle" && !w.streams?.recording);
      if (on === !!w.streams?.recording) return { none: null };
      return { kind: "record", on };
    }
    case "captions": {
      const now = !!st?.captions.on;
      const on = a.op === "on" || (a.op === "toggle" && !now);
      return on === now ? { none: null } : { kind: "captions", on };
    }
    case "globalLayer": {
      const l = st?.globalLayers.find((x) => x.id === a.id);
      if (!l) return { none: "That global layer was removed" };
      const now = l.visible !== false;
      const on = a.op === "on" || (a.op === "toggle" && !now);
      return on === now ? { none: null } : { kind: "globalLayer", id: a.id, on };
    }
    case "page":
      return { none: null };
  }
}

// ---- what a key shows -----------------------------------------------------------------------------

/** The tally colours: a program key's and a preview key's background. */
export const TALLY_PROGRAM = "#b4232a";
export const TALLY_PREVIEW = "#1f7a45";

/** A key's light from the switcher now: program tally and live/recording/fade-to-black red
 *  (`live`), preview tally, captions and shown layers green (`active`), with a tally background. */
export function keyState(a: TranseptAction, w: World): { highlight: Highlight; color: string | null } {
  const st = w.status;
  const sw: SwitcherStatus | undefined = st?.switcher;
  const none = { highlight: "none" as Highlight, color: null };
  switch (a.type) {
    case "previewInput":
    case "scenePreview": {
      // The engine's tally, as the tiles: a camera's key lights while a scene on a bus shows it.
      const s = sceneOf(a, st);
      const tally = s ? sceneTally(s, sw) : null;
      if (tally === "program") return { highlight: "live", color: TALLY_PROGRAM };
      if (tally === "preview") return { highlight: "active", color: TALLY_PREVIEW };
      return none;
    }
    case "auto":
      return sw?.inTransition ? { highlight: "active", color: null } : none;
    case "ftb":
      return sw?.ftb ? { highlight: "live", color: TALLY_PROGRAM } : none;
    case "live":
      return liveIds(w.streams).size ? { highlight: "live", color: TALLY_PROGRAM } : none;
    case "record":
      return w.streams?.recording ? { highlight: "live", color: TALLY_PROGRAM } : none;
    case "captions":
      return st?.captions.on && a.op !== "off" ? { highlight: "active", color: null } : none;
    case "globalLayer": {
      const l = st?.globalLayers.find((x) => x.id === a.id);
      return l && l.visible !== false && a.op !== "off" ? { highlight: "active", color: null } : none;
    }
    default:
      return none;
  }
}

/** An action with no state to light its key (cut, a preset, a scene not on a bus): its key or
 *  pad flashes when pressed instead. Pages don't. */
export function flashes(a: TranseptAction): boolean {
  return a.type === "cut" || a.type === "auto" || a.type === "preset" || a.type === "previewInput" || a.type === "scenePreview";
}

/** The second line of a key. */
export function detailOf(a: TranseptAction, w: World): string | null {
  const st = w.status;
  switch (a.type) {
    case "previewInput":
      return `Input ${a.index + 1}`;
    case "auto":
      return st?.switcher ? takeDetail(st.switcher.transition) : null;
    case "preset": {
      const cam = cameraOf(a, st);
      return cam ? cam.name : a.camera ? null : "Preview camera";
    }
    case "captions":
      return st?.captions.on ? "On" : "Off";
    case "globalLayer": {
      const l = st?.globalLayers.find((x) => x.id === a.id);
      return l ? (l.visible !== false ? "Shown" : "Hidden") : null;
    }
    default:
      return needsHold(a) ? "Hold" : null;
  }
}

/** What each key of a deck's page shows (every grid key: unbound ones dark). A key in
 *  `flashing` (pressed just now, see `flashes`) has the press flash's ring unless it is lit; a
 *  key in `holding` (a held action under way) has an amber ring. */
export function keyFaces(
  deck: Pick<DeckInfo, "cols" | "rows">,
  page: Record<string, Binding>,
  pageIndex: number,
  pageCount: number,
  w: World,
  flashing: ReadonlySet<number> = new Set(),
  flash: FlashColor = "green",
  holding: ReadonlySet<number> = new Set(),
): KeyFace[] {
  const ring = FLASH_COLORS.find((f) => f.value === flash)?.ring ?? null;
  const out: KeyFace[] = [];
  for (let key = 0; key < deck.cols * deck.rows; key++) {
    const b = page[String(key)];
    if (!b) {
      out.push({ key, label: "", highlight: "none" });
      continue;
    }
    const a = b.action;
    const s = keyState(a, w);
    let detail = detailOf(a, w);
    if (a.type === "page" && pageCount > 1) detail = `${pageIndex + 1} / ${pageCount}`;
    const f: KeyFace = {
      key,
      label: b.label?.trim() || actionLabel(a, w),
      detail,
      color: s.color ?? b.color ?? null,
      highlight: a.type === "page" && a.op === "go" && a.page === pageIndex ? "active" : s.highlight,
    };
    if (holding.has(key)) {
      f.highlight = "flash";
      f.ring = "#f5a623";
    } else if (ring && flashing.has(key) && flashes(a) && f.highlight === "none") {
      f.highlight = "flash";
      f.ring = ring;
    }
    out.push(f);
  }
  return out;
}
