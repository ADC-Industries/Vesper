// Settings ▸ Controllers' shared core (Oriel and Transept), plain TypeScript, unit tested: the
// mappings as an app keeps them on its computer (Stream Deck keys by deck and page, MIDI messages
// by input, kind, channel and number), pages, learning, export and import, pad lights and what a
// key shows. The actions themselves are the app's (`A`: an object with a `type`); the app names
// them, runs them and says what lights them.

/** An app's action: what a key, pad or message does (`type` names its kind). */
export interface BaseAction {
  type: string;
}

/** A key's or message's action, with how its key looks. */
export interface Binding<A extends BaseAction = BaseAction> {
  action: A;
  /** Instead of the action's own label. */
  label?: string;
  /** `#rrggbb` (else the action's own colour, or dark). */
  color?: string;
}

/** A deck's keys, page by page (key index → binding). */
export interface DeckMapping<A extends BaseAction = BaseAction> {
  /** The model (to offer the mapping to another deck of the same model). */
  model: string;
  pages: Record<string, Binding<A>>[];
  /** 0–100 %. */
  brightness?: number;
}

export type MidiKind = "note" | "cc" | "program";

/** A learned MIDI message and its action. */
export interface MidiBinding<A extends BaseAction = BaseAction> {
  /** The input (null: any input). */
  port: string | null;
  kind: MidiKind;
  /** 1–16. */
  channel: number;
  /** The note, controller or program number (0–127). */
  number: number;
  binding: Binding<A>;
}

/** Everything Settings ▸ Controllers keeps on this computer. */
export interface ControllersConfig<A extends BaseAction = BaseAction> {
  version: 1;
  /** By deck ID (model and serial number). */
  decks: Record<string, DeckMapping<A>>;
  midi: MidiBinding<A>[];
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

/** The Press flash setting's explanation, for what is plugged in; `examples`: the app's actions
 *  with no state of their own ("next, a macro, a clear…"). */
export function flashHint(snap: PluggedIn, examples: string): string {
  if (snap.decks.length) {
    const pads = snap.midi.some((m) => !!m.feedback) ? "; a MIDI pad's light flashes too" : "";
    return `The ring a Stream Deck key shows for a moment when pressed, for an action with no state of its own (${examples})${pads}. Off: nothing flashes.`;
  }
  return `A MIDI pad's light flashes for a moment when pressed, for an action with no state of its own (${examples}), in the pad's own colour (the colours are a Stream Deck's). Off: it doesn't flash.`;
}

/** At most this many pages per deck. */
export const MAX_PAGES = 10;

/** How long a key or pad lights when pressed, for an action with no state of its own (ms). */
export const FLASH_MS = 300;

export function emptyConfig<A extends BaseAction = BaseAction>(): ControllersConfig<A> {
  return { version: 1, decks: {}, midi: [] };
}

function isObj(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === "object" && !Array.isArray(v);
}

/** A binding read back (null: not one the app understands: `actionTypes`). */
function readBinding<A extends BaseAction>(v: unknown, actionTypes: ReadonlySet<string>): Binding<A> | null {
  if (!isObj(v) || !isObj(v.action) || typeof v.action.type !== "string" || !actionTypes.has(v.action.type)) return null;
  const out: Binding<A> = { action: v.action as unknown as A };
  if (typeof v.label === "string" && v.label.trim()) out.label = v.label;
  if (typeof v.color === "string" && /^#[0-9a-f]{6}$/i.test(v.color)) out.color = v.color.toLowerCase();
  return out;
}

/** A saved or imported configuration, checked (what isn't understood is left out: an action
 *  whose type isn't in `actionTypes`); null when it isn't a controllers file at all. */
export function readConfig<A extends BaseAction>(text: string | null, actionTypes: ReadonlySet<string>): ControllersConfig<A> | null {
  if (!text) return null;
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isObj(raw) || raw.version !== 1 || !isObj(raw.decks) || !Array.isArray(raw.midi)) return null;
  const out = emptyConfig<A>();
  for (const [id, d] of Object.entries(raw.decks)) {
    if (!isObj(d) || !Array.isArray(d.pages)) continue;
    const pages = d.pages.slice(0, MAX_PAGES).map((p) => {
      const page: Record<string, Binding<A>> = {};
      if (isObj(p)) {
        for (const [k, b] of Object.entries(p)) {
          const rb = readBinding<A>(b, actionTypes);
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
    const binding = readBinding<A>(m.binding, actionTypes);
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
export function writeConfig(c: ControllersConfig<BaseAction>): string {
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
export function adoptDecks<A extends BaseAction>(c: ControllersConfig<A>, connected: DeckInfo[]): ControllersConfig<A> {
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
export function deckMapping<A extends BaseAction>(c: ControllersConfig<A>, deck: DeckInfo): DeckMapping<A> {
  return c.decks[deck.id] ?? { model: deck.model, pages: [{}] };
}

/** `c` with a deck key's binding set (null: cleared) on `page`. */
export function setKey<A extends BaseAction>(c: ControllersConfig<A>, deck: DeckInfo, page: number, key: number, b: Binding<A> | null): ControllersConfig<A> {
  const m = deckMapping(c, deck);
  const pages = m.pages.map((p) => ({ ...p }));
  while (pages.length <= page) pages.push({});
  if (b) pages[page]![String(key)] = b;
  else delete pages[page]![String(key)];
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, model: deck.model, pages } } };
}

/** `c` with a page added after the last (up to `MAX_PAGES`). */
export function addPage<A extends BaseAction>(c: ControllersConfig<A>, deck: DeckInfo): ControllersConfig<A> {
  const m = deckMapping(c, deck);
  if (m.pages.length >= MAX_PAGES) return c;
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, model: deck.model, pages: [...m.pages, {}] } } };
}

/** `c` without page `page` (a deck keeps one page at least). */
export function removePage<A extends BaseAction>(c: ControllersConfig<A>, deck: DeckInfo, page: number): ControllersConfig<A> {
  const m = deckMapping(c, deck);
  if (m.pages.length <= 1) return { ...c, decks: { ...c.decks, [deck.id]: { ...m, pages: [{}] } } };
  return { ...c, decks: { ...c.decks, [deck.id]: { ...m, pages: m.pages.filter((_, i) => i !== page) } } };
}

/** A Stream Deck page action: next, previous, or go to one (0-based). */
export interface PageOp {
  /** The app's action type (`page`), when the action itself is passed. */
  type?: string;
  op: "next" | "prev" | "go";
  page?: number;
}

/** The page a page action goes to from `current` (`count` pages; next and previous wrap). */
export function pageAfter(a: PageOp, current: number, count: number): number {
  if (count <= 0) return 0;
  if (a.op === "go") return Math.min(count - 1, Math.max(0, a.page ?? 0));
  return (current + (a.op === "next" ? 1 : -1) + count) % count;
}

/** A page action's label. */
export function pageLabel(a: PageOp): string {
  return a.op === "go" ? `Page ${(a.page ?? 0) + 1}` : a.op === "next" ? "Next Page" : "Previous Page";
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
export function findMidi<A extends BaseAction>(c: ControllersConfig<A>, port: string, m: MidiMessage): MidiBinding<A> | null {
  const kind = midiKind(m);
  if (!kind) return null;
  const same = (b: MidiBinding<A>) => b.kind === kind && b.channel === m.channel && b.number === m.number;
  return c.midi.find((b) => same(b) && b.port === port) ?? c.midi.find((b) => same(b) && b.port === null) ?? null;
}

/** `c` with a message learned: an existing binding for it is kept (and its index returned);
 *  else a new one with `action`. */
export function learnMidi<A extends BaseAction>(c: ControllersConfig<A>, port: string, m: MidiMessage, action: A): { config: ControllersConfig<A>; index: number } | null {
  const kind = midiKind(m);
  if (!kind) return null;
  const at = c.midi.findIndex((b) => b.kind === kind && b.channel === m.channel && b.number === m.number && (b.port === port || b.port === null));
  if (at >= 0) return { config: c, index: at };
  const binding: MidiBinding<A> = { port, kind, channel: m.channel, number: m.number, binding: { action } };
  return { config: { ...c, midi: [...c.midi, binding] }, index: c.midi.length };
}

/** What a message does with its binding: a press (note on, a program change, a control change
 *  crossing to 64 or more), a fader value (0–1: a control change bound to a level, `fader`), or
 *  nothing. */
export function midiTrigger(fader: boolean, m: MidiMessage, lastValue: number | undefined): { press: true } | { fader: number } | null {
  if (fader) return m.kind === "cc" ? { fader: m.value / 127 } : null;
  if (m.kind === "noteOn" || m.kind === "program") return { press: true };
  if (m.kind === "cc" && m.value >= 64 && (lastValue === undefined || lastValue < 64)) return { press: true };
  return null;
}

/** A release, for an action held down (fade to black): a note off (or a note on at velocity 0),
 *  or a control change going below 64 from 64 or more. */
export function midiRelease(m: MidiMessage, lastValue: number | undefined): boolean {
  if (m.kind === "noteOff") return true;
  if (m.kind === "noteOn") return m.value === 0;
  if (m.kind === "cc") return m.value < 64 && lastValue !== undefined && lastValue >= 64;
  return false;
}

/** The MIDI inputs to open: every input (null) while learning or editing, or when a mapping is
 *  for any input; else the inputs the mappings name (none: no input opened). */
export function midiPorts(c: ControllersConfig<BaseAction>, all: boolean): string[] | null {
  if (all || c.midi.some((b) => b.port === null)) return null;
  return [...new Set(c.midi.map((b) => b.port!))].sort();
}

/** The note on that lights (or darkens) a learned note's pad: velocity 127 or 0. */
export function feedbackBytes(b: Pick<MidiBinding, "kind" | "channel" | "number">, on: boolean): number[] | null {
  if (b.kind === "note") return [0x90 | (b.channel - 1), b.number, on ? 127 : 0];
  if (b.kind === "cc") return [0xb0 | (b.channel - 1), b.number, on ? 127 : 0];
  return null;
}

/** A MIDI pad's light, by its input and message (also its press-flash entry). */
export function midiLightKey(mb: Pick<MidiBinding, "port" | "kind" | "channel" | "number">): string {
  return `midi|${mb.port}|${mb.kind}|${mb.channel}|${mb.number}`;
}

// ---- what a key shows -----------------------------------------------------------------------------

/** `active`: a green ring; `live`: a red ring; `flash`: pressed just now (the ring in
 *  `KeyFace.ring`, the press flash's colour). */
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

/** A protocol colour (0–1 channels) as `#rrggbb`. */
export function hexColor(c: { r: number; g: number; b: number } | null | undefined): string | null {
  if (!c) return null;
  const h = (v: number) =>
    Math.round(Math.min(1, Math.max(0, v)) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${h(c.r)}${h(c.g)}${h(c.b)}`;
}
