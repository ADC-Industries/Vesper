// Settings ▸ Controllers, plain TypeScript, unit tested: what a Stream Deck key or a MIDI
// message does (a Vesper action: the same commands the Show page's buttons send), the mappings
// as Oriel keeps them on this computer (Stream Deck keys by deck and page, MIDI messages by
// input, kind, channel and number), learning, pages, export and import, and what each key shows
// (its label, colour and highlight from the live show state).

import type { Command, Layer, PlaylistDetail, ShowState } from "$protocol";
import { faderToDb, roundDb } from "../pages/show/audio";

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

/** A protocol colour (0–1 channels) as `#rrggbb`. */
export function hexColor(c: { r: number; g: number; b: number } | null | undefined): string | null {
  if (!c) return null;
  const h = (v: number) =>
    Math.round(Math.min(1, Math.max(0, v)) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${h(c.r)}${h(c.g)}${h(c.b)}`;
}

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
      return a.op === "go" ? `Page ${(a.page ?? 0) + 1}` : a.op === "next" ? "Next Page" : "Previous Page";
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

// ---- the mappings --------------------------------------------------------------------------------

/** A key's or message's action, with how its key looks. */
export interface Binding {
  action: ControllerAction;
  /** Instead of the action's own label. */
  label?: string;
  /** `#rrggbb` (else the document's colour, or dark). */
  color?: string;
}

/** A deck's keys, page by page (key index → binding). */
export interface DeckMapping {
  /** The model (to offer the mapping to another deck of the same model). */
  model: string;
  pages: Record<string, Binding>[];
  /** 0–100 %. */
  brightness?: number;
}

export type MidiKind = "note" | "cc" | "program";

/** A learned MIDI message and its action. */
export interface MidiBinding {
  /** The input (null: any input). */
  port: string | null;
  kind: MidiKind;
  /** 1–16. */
  channel: number;
  /** The note, controller or program number (0–127). */
  number: number;
  binding: Binding;
}

/** Everything Settings ▸ Controllers keeps on this computer. */
export interface ControllersConfig {
  version: 1;
  /** By deck ID (model and serial number). */
  decks: Record<string, DeckMapping>;
  midi: MidiBinding[];
  /** The ring a Stream Deck key shows for a moment when pressed (absent: green). */
  flash?: FlashColor;
}

/** A press flash's colour, or none. */
export type FlashColor = "green" | "white" | "blue" | "amber" | "off";

/** The press flash choices (Settings ▸ Controllers), with the ring's colour (`off`: none). */
export const FLASH_COLORS: { value: FlashColor; label: string; ring: string | null }[] = [
  { value: "green", label: "Green", ring: "#2fbf71" },
  { value: "white", label: "White", ring: "#ffffff" },
  { value: "blue", label: "Blue", ring: "#3b8cff" },
  { value: "amber", label: "Amber", ring: "#f5a623" },
  { value: "off", label: "Off", ring: null },
];

/** What Settings ▸ Controllers needs to know of the controllers plugged in (the snapshot's). */
export interface PluggedIn {
  decks: unknown[];
  midi: { name: string; feedback?: boolean }[];
}

/** The Press flash setting is shown: a Stream Deck is plugged in (its keys' ring), or a MIDI
 *  controller with pad lights (a pad's light flashes). */
export function flashShown(snap: PluggedIn): boolean {
  return snap.decks.length > 0 || snap.midi.some((m) => !!m.feedback);
}

/** The Press flash setting's explanation, for what is plugged in. */
export function flashHint(snap: PluggedIn): string {
  if (snap.decks.length) {
    const pads = snap.midi.some((m) => !!m.feedback) ? "; a MIDI pad's light flashes too" : "";
    return `The ring a Stream Deck key shows for a moment when pressed, for an action with no state of its own (next, a macro, a clear…)${pads}. Off: nothing flashes.`;
  }
  return "A MIDI pad's light flashes for a moment when pressed, for an action with no state of its own (next, a macro, a clear…), in the pad's own colour (the colours are a Stream Deck's). Off: it doesn't flash.";
}

/** At most this many pages per deck. */
export const MAX_PAGES = 10;

export function emptyConfig(): ControllersConfig {
  return { version: 1, decks: {}, midi: [] };
}

const ACTION_TYPES = new Set<string>(ACTION_KINDS.map((k) => k.type));

function isObj(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === "object" && !Array.isArray(v);
}

/** A binding read back (null: not one Oriel understands). */
function readBinding(v: unknown): Binding | null {
  if (!isObj(v) || !isObj(v.action) || typeof v.action.type !== "string" || !ACTION_TYPES.has(v.action.type)) return null;
  const out: Binding = { action: v.action as unknown as ControllerAction };
  if (typeof v.label === "string" && v.label.trim()) out.label = v.label;
  if (typeof v.color === "string" && /^#[0-9a-f]{6}$/i.test(v.color)) out.color = v.color.toLowerCase();
  return out;
}

/** A saved or imported configuration, checked (what isn't understood is left out); null when it
 *  isn't a controllers file at all. */
export function readConfig(text: string | null): ControllersConfig | null {
  if (!text) return null;
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isObj(raw) || raw.version !== 1 || !isObj(raw.decks) || !Array.isArray(raw.midi)) return null;
  const out = emptyConfig();
  for (const [id, d] of Object.entries(raw.decks)) {
    if (!isObj(d) || !Array.isArray(d.pages)) continue;
    const pages = d.pages.slice(0, MAX_PAGES).map((p) => {
      const page: Record<string, Binding> = {};
      if (isObj(p)) {
        for (const [k, b] of Object.entries(p)) {
          const rb = readBinding(b);
          if (rb && /^\d+$/.test(k)) page[k] = rb;
        }
      }
      return page;
    });
    out.decks[id] = { model: typeof d.model === "string" ? d.model : "", pages: pages.length ? pages : [{}] };
    if (typeof d.brightness === "number") out.decks[id].brightness = Math.min(100, Math.max(0, Math.round(d.brightness)));
  }
  for (const m of raw.midi) {
    if (!isObj(m)) continue;
    const binding = readBinding(m.binding);
    const kind = m.kind;
    if (!binding || (kind !== "note" && kind !== "cc" && kind !== "program")) continue;
    const channel = Number(m.channel);
    const number = Number(m.number);
    if (!(channel >= 1 && channel <= 16 && number >= 0 && number <= 127)) continue;
    out.midi.push({ port: typeof m.port === "string" ? m.port : null, kind, channel, number, binding });
  }
  if (FLASH_COLORS.some((f) => f.value === raw.flash)) out.flash = raw.flash as FlashColor;
  return out;
}

/** The configuration as a file (export) or for local storage. */
export function writeConfig(c: ControllersConfig): string {
  return JSON.stringify(c, null, 2);
}

/** A connected deck (the desktop shell's `DeckInfo`). */
export interface DeckInfo {
  id: string;
  model: string;
  productId: number;
  serial: string;
  cols: number;
  rows: number;
  /** Keys without a display after the grid. */
  buttons: number;
  keyPx: number;
}

/** An imported file's decks matched to this computer's: a mapping for a deck that isn't here
 *  goes to a connected deck of the same model that has none (in order); the rest are kept. */
export function adoptDecks(c: ControllersConfig, connected: DeckInfo[]): ControllersConfig {
  const decks = { ...c.decks };
  const free = connected.filter((d) => !decks[d.id]);
  for (const [id, m] of Object.entries(c.decks)) {
    if (connected.some((d) => d.id === id)) continue;
    const i = free.findIndex((d) => d.model === m.model);
    if (i < 0) continue;
    decks[free[i]!.id] = m;
    delete decks[id];
    free.splice(i, 1);
  }
  return { ...c, decks };
}

/** A deck's mapping (a new one: one empty page). */
export function deckMapping(c: ControllersConfig, deck: DeckInfo): DeckMapping {
  return c.decks[deck.id] ?? { model: deck.model, pages: [{}] };
}

/** `c` with a deck key's binding set (null: cleared) on `page`. */
export function setKey(c: ControllersConfig, deck: DeckInfo, page: number, key: number, b: Binding | null): ControllersConfig {
  const m = deckMapping(c, deck);
  const pages = m.pages.map((p) => ({ ...p }));
  while (pages.length <= page) pages.push({});
  if (b) pages[page]![String(key)] = b;
  else delete pages[page]![String(key)];
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, model: deck.model, pages } } };
}

/** `c` with a page added after the last (up to `MAX_PAGES`). */
export function addPage(c: ControllersConfig, deck: DeckInfo): ControllersConfig {
  const m = deckMapping(c, deck);
  if (m.pages.length >= MAX_PAGES) return c;
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, model: deck.model, pages: [...m.pages, {}] } } };
}

/** `c` without page `page` (a deck keeps one page at least). */
export function removePage(c: ControllersConfig, deck: DeckInfo, page: number): ControllersConfig {
  const m = deckMapping(c, deck);
  if (m.pages.length <= 1) return { ...c, decks: { ...c.decks, [deck.id]: { ...m, pages: [{}] } } };
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, pages: m.pages.filter((_, i) => i !== page) } } };
}

/** The page a page action goes to from `current` (`count` pages; next and previous wrap). */
export function pageAfter(a: Extract<ControllerAction, { type: "page" }>, current: number, count: number): number {
  if (count <= 0) return 0;
  if (a.op === "go") return Math.min(count - 1, Math.max(0, a.page ?? 0));
  return (current + (a.op === "next" ? 1 : -1) + count) % count;
}

// ---- MIDI -----------------------------------------------------------------------------------------

/** A message from a controller (the desktop shell's `MidiMessage`). */
export type MidiMessage =
  | { kind: "noteOn" | "noteOff" | "cc"; channel: number; number: number; value: number }
  | { kind: "program"; channel: number; number: number };

/** The kind a message is learned and matched as (a release isn't learned). */
export function midiKind(m: MidiMessage): MidiKind | null {
  return m.kind === "noteOn" || m.kind === "noteOff" ? "note" : m.kind === "cc" ? "cc" : m.kind === "program" ? "program" : null;
}

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** How a learned message is shown: "Note C3 (60) · ch 1", "CC 7 · ch 2". */
export function midiLabel(b: Pick<MidiBinding, "kind" | "channel" | "number">): string {
  const what =
    b.kind === "note" ? `Note ${NOTE_NAMES[b.number % 12]}${Math.floor(b.number / 12) - 2} (${b.number})` : b.kind === "cc" ? `CC ${b.number}` : `Program ${b.number + 1}`;
  return `${what} · ch ${b.channel}`;
}

/** The binding of a message from `port`, if one was learned (one for this input first, then
 *  one for any input). */
export function findMidi(c: ControllersConfig, port: string, m: MidiMessage): MidiBinding | null {
  const kind = midiKind(m);
  if (!kind) return null;
  const same = (b: MidiBinding) => b.kind === kind && b.channel === m.channel && b.number === m.number;
  return c.midi.find((b) => same(b) && b.port === port) ?? c.midi.find((b) => same(b) && b.port === null) ?? null;
}

/** `c` with a message learned: an existing binding for it is kept (and its index returned);
 *  else a new one with `action`. */
export function learnMidi(c: ControllersConfig, port: string, m: MidiMessage, action: ControllerAction): { config: ControllersConfig; index: number } | null {
  const kind = midiKind(m);
  if (!kind) return null;
  const at = c.midi.findIndex((b) => b.kind === kind && b.channel === m.channel && b.number === m.number && (b.port === port || b.port === null));
  if (at >= 0) return { config: c, index: at };
  const binding: MidiBinding = { port, kind, channel: m.channel, number: m.number, binding: { action } };
  return { config: { ...c, midi: [...c.midi, binding] }, index: c.midi.length };
}

/** What a message does with its binding: a press (note on, a program change, a control change
 *  crossing to 64 or more), a fader value (0–1, a control change bound to a level), or nothing. */
export function midiTrigger(b: MidiBinding, m: MidiMessage, lastValue: number | undefined): { press: true } | { fader: number } | null {
  if (b.binding.action.type === "volume") return m.kind === "cc" ? { fader: m.value / 127 } : null;
  if (m.kind === "noteOn" || m.kind === "program") return { press: true };
  if (m.kind === "cc" && m.value >= 64 && (lastValue === undefined || lastValue < 64)) return { press: true };
  return null;
}

/** The MIDI inputs to open: every input (null) while learning or editing, or when a mapping is
 *  for any input; else the inputs the mappings name (none: no input opened). */
export function midiPorts(c: ControllersConfig, all: boolean): string[] | null {
  if (all || c.midi.some((b) => b.port === null)) return null;
  return [...new Set(c.midi.map((b) => b.port!))].sort();
}

/** The note on that lights (or darkens) a learned note's pad: velocity 127 or 0. */
export function feedbackBytes(b: MidiBinding, on: boolean): number[] | null {
  if (b.kind === "note") return [0x90 | (b.channel - 1), b.number, on ? 127 : 0];
  if (b.kind === "cc") return [0xb0 | (b.channel - 1), b.number, on ? 127 : 0];
  return null;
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

/** `flash`: pressed just now (the ring in `KeyFace.ring`, the press flash's colour). */
export type Highlight = "none" | "active" | "live" | "flash";

/** What a Stream Deck key shows (the desktop shell's `KeyFace`). */
export interface KeyFace {
  key: number;
  label: string;
  detail?: string | null;
  color?: string | null;
  highlight: Highlight;
  /** A `flash` ring's colour, `#rrggbb`. */
  ring?: string;
}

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

/** How long a key or pad lights when pressed, for an action with no state of its own (ms). */
export const FLASH_MS = 300;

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
