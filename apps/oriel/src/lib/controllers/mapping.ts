// Settings ▸ Controllers, plain TypeScript, unit tested: what a Stream Deck key or a MIDI
// message does (a Vesper action: the same commands the Show page's buttons send), the mappings
// as Oriel keeps them on this computer (Stream Deck keys by deck and page, MIDI messages by
// input, kind, channel and number), learning, pages, export and import, and what each key shows
// (its label, colour and highlight from the live show state). The parts every app shares (the
// mapping model, pages, MIDI learning, pad lights, key faces) are `@vesper/client/controllers`.

import type { Command, Layer, PlaylistDetail, ShowState } from "$protocol";
import * as core from "@vesper/client/controllers";
import { FLASH_COLORS, hexColor, pageLabel, type DeckInfo, type FlashColor, type Highlight, type KeyFace } from "@vesper/client/controllers";
import { faderToDb, roundDb } from "../pages/show/audio";

export {
  addPage,
  adoptDecks,
  deckMapping,
  feedbackBytes,
  findMidi,
  FLASH_COLORS,
  FLASH_MS,
  flashShown,
  hexColor,
  learnMidi,
  MAX_PAGES,
  midiKind,
  midiLabel,
  midiPorts,
  pageAfter,
  removePage,
  setKey,
  writeConfig,
} from "@vesper/client/controllers";
export type { DeckInfo, FlashColor, Highlight, KeyFace, MidiKind, MidiMessage, PluggedIn } from "@vesper/client/controllers";

// ---- actions ----------------------------------------------------------------------------------

export type TimerOp = "start" | "stop" | "reset" | "toggle";
export type ShowOp = "show" | "hide" | "toggle";
export type FaderTarget = "master" | "audio" | "media" | "slide";

/** What a key, pad or message does. */
export type ControllerAction =
  | { type: "next" }
  | { type: "prev" }
  /** A slide of the current presentation, by its 0-based index. */
  | { type: "slide"; index: number }
  /** The first slide of a group (cue) of the current presentation, by its name. */
  | { type: "section"; name: string }
  | { type: "macro"; id: string }
  | { type: "clearAll" }
  | { type: "clearLayer"; layer: Layer }
  | { type: "clearGroup"; id: string }
  | { type: "look"; id: string }
  | { type: "timer"; id: string; op: TimerOp }
  | { type: "message"; id: string; op: ShowOp }
  | { type: "prop"; id: string }
  | { type: "playlistItem"; dir: "next" | "prev" }
  | { type: "stageMessage"; text: string; op: ShowOp }
  /** Stream Deck pages (a deck key only). */
  | { type: "page"; op: "next" | "prev" | "go"; page?: number }
  /** A level, from a MIDI fader or knob (control change only). */
  | { type: "volume"; target: FaderTarget };

export type ActionType = ControllerAction["type"];

/** The action kinds offered, in the editor's order (`fader`: MIDI control change only;
 *  `deck`: Stream Deck keys only). */
export const ACTION_KINDS: { type: ActionType; label: string; deck?: boolean; fader?: boolean }[] = [
  { type: "next", label: "Next slide" },
  { type: "prev", label: "Previous slide" },
  { type: "slide", label: "Go to slide" },
  { type: "section", label: "Go to group (cue)" },
  { type: "playlistItem", label: "Playlist item next / previous" },
  { type: "macro", label: "Macro" },
  { type: "look", label: "Look" },
  { type: "clearAll", label: "Clear all" },
  { type: "clearLayer", label: "Clear layer" },
  { type: "clearGroup", label: "Clear group" },
  { type: "timer", label: "Timer" },
  { type: "message", label: "Message" },
  { type: "prop", label: "Prop (show / hide)" },
  { type: "stageMessage", label: "Stage message" },
  { type: "page", label: "Stream Deck page", deck: true },
  { type: "volume", label: "Volume (fader)", fader: true },
];

/** The layers a key can clear. */
export const CLEAR_LAYERS: { value: Layer; label: string }[] = [
  { value: "slide", label: "Slide" },
  { value: "media", label: "Media" },
  { value: "props", label: "Props" },
  { value: "messages", label: "Messages" },
  { value: "announcements", label: "Announcements" },
  { value: "audio", label: "Audio" },
  { value: "videoInput", label: "Video input" },
];

export const FADER_TARGETS: { value: FaderTarget; label: string }[] = [
  { value: "master", label: "Master" },
  { value: "audio", label: "Audio layer" },
  { value: "media", label: "Media layer" },
  { value: "slide", label: "Foreground video" },
];

/** A new action of `type` with its first choices filled in (the first document of its kind). */
export function newAction(type: ActionType, docs: Docs): ControllerAction {
  const first = (l: { id: string }[]) => l[0]?.id ?? "";
  switch (type) {
    case "slide":
      return { type, index: 0 };
    case "section":
      return { type, name: "Chorus" };
    case "macro":
      return { type, id: first(docs.macros) };
    case "clearLayer":
      return { type, layer: "slide" };
    case "clearGroup":
      return { type, id: first(docs.clearGroups) };
    case "look":
      return { type, id: first(docs.looks) };
    case "timer":
      return { type, id: first(docs.timers), op: "toggle" };
    case "message":
      return { type, id: first(docs.messages), op: "toggle" };
    case "prop":
      return { type, id: first(docs.props) };
    case "playlistItem":
      return { type, dir: "next" };
    case "stageMessage":
      return { type, text: "", op: "toggle" };
    case "page":
      return { type, op: "next" };
    case "volume":
      return { type, target: "master" };
    default:
      return { type } as ControllerAction;
  }
}

// ---- documents the actions name -------------------------------------------------------------

export interface NamedDoc {
  id: string;
  name: string;
  /** `#rrggbb` (macros, clear groups). */
  color?: string | null;
}

/** The documents the editor offers and labels come from. */
export interface Docs {
  macros: NamedDoc[];
  looks: NamedDoc[];
  clearGroups: NamedDoc[];
  timers: NamedDoc[];
  messages: NamedDoc[];
  props: NamedDoc[];
}

export const NO_DOCS: Docs = { macros: [], looks: [], clearGroups: [], timers: [], messages: [], props: [] };

function nameOf(list: NamedDoc[], id: string): string | null {
  return list.find((d) => d.id === id)?.name ?? null;
}

const LAYER_NAMES: Record<string, string> = Object.fromEntries(CLEAR_LAYERS.map((l) => [l.value, l.label]));
const OP_WORD: Record<string, string> = { start: "Start", stop: "Stop", reset: "Reset", toggle: "", show: "Show", hide: "Hide" };

/** What an action is called on a key and in the lists. */
export function actionLabel(a: ControllerAction, docs: Docs): string {
  const op = (o: string, name: string) => (OP_WORD[o] ? `${OP_WORD[o]} ${name}` : name);
  switch (a.type) {
    case "next":
      return "Next";
    case "prev":
      return "Previous";
    case "slide":
      return `Slide ${a.index + 1}`;
    case "section":
      return a.name || "Group";
    case "macro":
      return nameOf(docs.macros, a.id) ?? "Macro";
    case "clearAll":
      return "Clear All";
    case "clearLayer":
      return `Clear ${LAYER_NAMES[a.layer] ?? a.layer}`;
    case "clearGroup":
      return nameOf(docs.clearGroups, a.id) ?? "Clear group";
    case "look":
      return nameOf(docs.looks, a.id) ?? "Look";
    case "timer":
      return op(a.op, nameOf(docs.timers, a.id) ?? "Timer");
    case "message":
      return op(a.op, nameOf(docs.messages, a.id) ?? "Message");
    case "prop":
      return nameOf(docs.props, a.id) ?? "Prop";
    case "playlistItem":
      return a.dir === "next" ? "Next Item" : "Previous Item";
    case "stageMessage":
      return a.op === "hide" ? "Clear Stage Message" : a.text || "Stage Message";
    case "page":
      return pageLabel(a);
    case "volume":
      return `${FADER_TARGETS.find((t) => t.value === a.target)?.label ?? "Master"} level`;
  }
}

/** The document an action names is missing (deleted, or another collection's). */
export function actionMissing(a: ControllerAction, docs: Docs): boolean {
  const list: Partial<Record<ActionType, NamedDoc[]>> = {
    macro: docs.macros,
    look: docs.looks,
    clearGroup: docs.clearGroups,
    timer: docs.timers,
    message: docs.messages,
    prop: docs.props,
  };
  const l = list[a.type];
  return !!l && "id" in a && !l.some((d) => d.id === a.id);
}

// ---- the mappings (Oriel's actions in the shared model) ---------------------------------------------

export type Binding = core.Binding<ControllerAction>;
export type DeckMapping = core.DeckMapping<ControllerAction>;
export type MidiBinding = core.MidiBinding<ControllerAction>;
export type ControllersConfig = core.ControllersConfig<ControllerAction>;

/** The Press flash setting's explanation, for what is plugged in. */
export function flashHint(snap: core.PluggedIn): string {
  return core.flashHint(snap, "next, a macro, a clear…");
}

export function emptyConfig(): ControllersConfig {
  return core.emptyConfig<ControllerAction>();
}

const ACTION_TYPES = new Set<string>(ACTION_KINDS.map((k) => k.type));

/** A saved or imported configuration, checked (what isn't understood is left out); null when it
 *  isn't a controllers file at all. */
export function readConfig(text: string | null): ControllersConfig | null {
  return core.readConfig<ControllerAction>(text, ACTION_TYPES);
}

/** What a message does with its binding: a press (note on, a program change, a control change
 *  crossing to 64 or more), a fader value (0–1, a control change bound to a level), or nothing. */
export function midiTrigger(b: MidiBinding, m: core.MidiMessage, lastValue: number | undefined): { press: true } | { fader: number } | null {
  return core.midiTrigger(b.binding.action.type === "volume", m, lastValue);
}

// ---- running an action ----------------------------------------------------------------------------

/** What `dispatch` needs from Oriel's session. */
export interface DispatchContext {
  run(c: Command): unknown;
  state(): ShowState | null;
  /** The slides of a presentation if Oriel has it (index, group name). */
  slides(presentation: string): { index: number; sectionName: string; sectionStart: boolean }[] | null;
  /** The presentation open in Oriel (used when nothing is live). */
  openPresentation(): { id: string; playlistItem: { playlist: string; item: string } | null } | null;
  /** A playlist's items, if Oriel has it (the open playlist). */
  playlist(id: string | null): PlaylistDetail | null;
}

/** The presentation "current" means: the live one, else the one open in Oriel. */
function current(ctx: DispatchContext): { id: string; playlistItem: { playlist: string; item: string } | null } | null {
  const live = ctx.state()?.layers.slide;
  if (live) return { id: live.presentation, playlistItem: live.playlist };
  return ctx.openPresentation();
}

/** The command an action sends now (null: nothing to do, such as a page action, or no
 *  presentation to go to). `fader` (0–1) is a level action's value. */
export function commandFor(a: ControllerAction, ctx: DispatchContext, fader = 0): Command | null {
  const st = ctx.state();
  switch (a.type) {
    case "next":
      return { type: "next" };
    case "prev":
      return { type: "prev" };
    case "slide":
    case "section": {
      const cur = current(ctx);
      if (!cur) return null;
      let index = a.type === "slide" ? a.index : -1;
      if (a.type === "section") {
        const want = a.name.trim().toLowerCase();
        const s = ctx.slides(cur.id)?.find((x) => x.sectionStart && x.sectionName.trim().toLowerCase() === want);
        if (!s) return null;
        index = s.index;
      }
      return { type: "triggerSlide", presentation: cur.id, index, ...(cur.playlistItem ? { playlistItem: cur.playlistItem } : {}) };
    }
    case "macro":
      return a.id ? { type: "triggerMacro", macro: a.id } : null;
    case "clearAll":
      return { type: "clearAll" };
    case "clearLayer":
      return { type: "clearLayer", layer: a.layer };
    case "clearGroup":
      return a.id ? { type: "clearGroup", id: a.id } : null;
    case "look":
      return a.id ? { type: "setLook", look: a.id } : null;
    case "timer": {
      if (!a.id) return null;
      let op = a.op;
      if (op === "toggle") op = st?.timers.find((t) => t.id === a.id)?.state === "running" ? "stop" : "start";
      return op === "start" ? { type: "timerStart", timer: a.id } : op === "stop" ? { type: "timerStop", timer: a.id } : { type: "timerReset", timer: a.id };
    }
    case "message": {
      if (!a.id) return null;
      let op = a.op;
      if (op === "toggle") op = st?.layers.messages.some((m) => m.message === a.id) ? "hide" : "show";
      return op === "show" ? { type: "messageShow", message: a.id } : { type: "messageHide", message: a.id };
    }
    case "prop":
      return a.id ? { type: "propToggle", prop: a.id } : null;
    case "playlistItem": {
      const live = st?.layers.slide?.playlist ?? null;
      const open = ctx.openPresentation()?.playlistItem ?? null;
      const ref = live ?? open;
      const pl = ctx.playlist(ref?.playlist ?? null);
      if (!pl) return null;
      const items = pl.items.filter((it) => it.enabled && it.kind.type !== "header" && it.kind.type !== "placeholder" && it.kind.type !== "unknown" && it.kind.type !== "unsupported");
      const at = ref ? items.findIndex((it) => it.id === ref.item) : -1;
      const to = at < 0 ? (a.dir === "next" ? items[0] : undefined) : items[at + (a.dir === "next" ? 1 : -1)];
      return to ? { type: "triggerPlaylistItem", playlist: pl.id, item: to.id } : null;
    }
    case "stageMessage": {
      let op = a.op;
      if (op === "toggle") op = st?.stageMessage ? "hide" : "show";
      if (op === "hide") return { type: "stageMessageClear" };
      return a.text.trim() ? { type: "stageMessage", text: a.text } : null;
    }
    case "page":
      return null;
    case "volume": {
      const db = roundDb(faderToDb(fader));
      return a.target === "master" ? { type: "setVolume", target: "master", db } : { type: "setVolume", target: "layer", layer: a.target, db };
    }
  }
}

// ---- what a key shows -----------------------------------------------------------------------------

/** Whether an action's document is on now (its look, prop, message, running timer, stage
 *  message), or its slide is live. */
export function highlightOf(a: ControllerAction, st: ShowState | null): Highlight {
  if (!st) return "none";
  switch (a.type) {
    case "look":
      return st.activeLook === a.id ? "active" : "none";
    case "prop":
      return st.layers.props.some((p) => p.prop === a.id) ? "active" : "none";
    case "message":
      return a.op !== "hide" && st.layers.messages.some((m) => m.message === a.id) ? "active" : "none";
    case "timer":
      return a.op !== "reset" && st.timers.find((t) => t.id === a.id)?.state === "running" ? "active" : "none";
    case "stageMessage":
      return a.op !== "hide" && !!st.stageMessage && (a.op === "toggle" || st.stageMessage.text === a.text) ? "active" : "none";
    case "slide":
      return st.layers.slide?.slideIndex === a.index ? "live" : "none";
    case "section": {
      const live = st.layers.slide;
      return live && live.sectionName.trim().toLowerCase() === a.name.trim().toLowerCase() ? "live" : "none";
    }
    default:
      return "none";
  }
}

/** An action with no state to light its key (next, previous, go to a slide or group, a macro, a
 *  clear, a playlist item, a timer reset, hiding a message or the stage message): its key or pad
 *  flashes when pressed instead. Pages, levels and toggles don't. */
export function flashes(a: ControllerAction): boolean {
  switch (a.type) {
    case "next":
    case "prev":
    case "slide":
    case "section":
    case "macro":
    case "clearAll":
    case "clearLayer":
    case "clearGroup":
    case "playlistItem":
      return true;
    case "timer":
      return a.op === "reset";
    case "message":
    case "stageMessage":
      return a.op === "hide";
    default:
      return false;
  }
}

/** The second line of a next or previous key: the group of the slide it goes to. */
export function detailOf(a: ControllerAction, st: ShowState | null, slides: DispatchContext["slides"]): string | null {
  if (!st) return null;
  if (a.type === "next") return st.cursor?.sectionName || null;
  if (a.type === "prev") {
    const live = st.layers.slide;
    if (!live || live.slideIndex <= 0) return null;
    return slides(live.presentation)?.find((s) => s.index === live.slideIndex - 1)?.sectionName || null;
  }
  return null;
}

/** The colour of an action's document (macros, clear groups). */
function docColor(a: ControllerAction, docs: Docs): string | null {
  if (a.type === "macro") return docs.macros.find((d) => d.id === a.id)?.color ?? null;
  if (a.type === "clearGroup") return docs.clearGroups.find((d) => d.id === a.id)?.color ?? null;
  return null;
}

/** What each key of a deck's page shows (every grid key: unbound ones dark). A page key says
 *  which page is up. A key in `flashing` (pressed just now, see `flashes`) has the press
 *  flash's ring (`flash`, green unless set; none when off) unless it is active or live. */
export function keyFaces(
  deck: Pick<DeckInfo, "cols" | "rows">,
  page: Record<string, Binding>,
  pageIndex: number,
  pageCount: number,
  docs: Docs,
  st: ShowState | null,
  slides: DispatchContext["slides"],
  flashing: ReadonlySet<number> = new Set(),
  flash: FlashColor = "green",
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
    let detail = detailOf(a, st, slides);
    if (a.type === "page" && pageCount > 1) detail = `${pageIndex + 1} / ${pageCount}`;
    out.push({
      key,
      label: b.label?.trim() || actionLabel(a, docs),
      detail,
      color: b.color ?? docColor(a, docs),
      highlight: a.type === "page" && a.op === "go" && a.page === pageIndex ? "active" : highlightOf(a, st),
    });
    const f = out[out.length - 1]!;
    if (ring && flashing.has(key) && flashes(a) && f.highlight === "none") {
      f.highlight = "flash";
      f.ring = ring;
    }
  }
  return out;
}
