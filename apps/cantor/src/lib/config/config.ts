// Config (the owner's design, CantorConfig; the minimum built): what its sections read from the
// desk's state and Cantor's status, and the commands each change makes. Pure (unit tested).
//
// - Inputs & outputs: the output endpoints and who listens to each (with what kind of thing it
//   is), Identify for a listener or a desk input, and the IDN sources the desk can take with Add
//   (their channels routed onto free desk inputs of the desk's own receiver, the engine's
//   `route`) and Take off (those routes cleared). The desk routes only onto its own receiver.
// - Desk: names and colours of channels, buses, DCAs and mute groups; Vesper's custom layers.
// - Monitoring & IEM: the talkback microphone's channel, which auxes are wedges, this PC's
//   headphones output.
// - Snapshots: what a recall takes and its default fade; the recall safes.
// - Engine: the clock and the block size ("Apply & restart audio").

import type { CantorCommand, CantorLayer, CantorLayerStrip, CantorOscClient, CantorOscCount, CantorRecallScope, CantorSource, CantorSources, CantorSurfaces, PutCantorSurfaces } from "$protocol";

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);

export type SectionId = "routing" | "io" | "desk" | "monitoring" | "snapshots" | "surfaces" | "engine";

export const SECTIONS: { id: SectionId; label: string; hint: string }[] = [
  { id: "routing", label: "Routing", hint: "Where inputs come from and outputs go" },
  { id: "io", label: "Inputs & outputs", hint: "Sources on IDN, named outputs, who listens" },
  { id: "desk", label: "Desk", hint: "Names, colours, custom layers" },
  { id: "monitoring", label: "Monitoring & IEM", hint: "Talkback, wedges, headphones" },
  { id: "snapshots", label: "Snapshots", hint: "Recall scope, fade, safes" },
  { id: "surfaces", label: "Control surfaces", hint: "Mackie Control faders, OSC tablets" },
  { id: "engine", label: "Engine", hint: "Clock, block size, the desk on or off" },
];

/** The section a URL hash names (`#config/routing`), else the first. */
export function sectionOf(name: string): SectionId {
  return SECTIONS.find((s) => s.id === name)?.id ?? "routing";
}

/** Config ▸ Control surfaces' OSC allow list as typed (addresses split by commas, spaces or
 *  lines), and what's wrong with it (null: nothing; the server checks again). OSC has no
 *  password, so it takes at least one address. */
export function readAllowList(text: string): { allow: string[]; problem: string | null } {
  const allow = [...new Set(text.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean))];
  if (allow.length === 0) return { allow, problem: "List at least one address: OSC has no password" };
  const v4 = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/;
  const bad = allow.find((a) => !v4.test(a) && !(a.includes(":") && /^[0-9a-f:.]+$/i.test(a)));
  if (bad) return { allow, problem: `“${bad}” isn't an IP address (such as 192.168.1.40)` };
  if (allow.length > MAX_OSC_ALLOW) return { allow, problem: `At most ${MAX_OSC_ALLOW} addresses` };
  return { allow, problem: null };
}

/** An OSC port as typed: 1024–65535, else why not. */
export function oscPortProblem(port: number): string | null {
  return Number.isInteger(port) && port >= 1024 && port <= 65535 ? null : "The OSC port is 1024 to 65535";
}

/** The most addresses an OSC allow list holds (protocol's `CANTOR_MAX_OSC_ALLOW`). */
export const MAX_OSC_ALLOW = 32;

/** How often Control surfaces reads who is on the OSC port while it shows them (ms); it reads
 *  them at once too when the status's counts change. */
export const OSC_PEOPLE_EVERY_MS = 10_000;

/** How long ago, in words: "just now", "12 s ago", "3 min ago", "2 h ago". */
export function agoText(s: number): string {
  const t = Math.max(0, Math.floor(s));
  if (t < 2) return "just now";
  if (t < 60) return `${t} s ago`;
  if (t < 3600) return `${Math.floor(t / 60)} min ago`;
  return `${Math.floor(t / 3600)} h ago`;
}

/** Seconds since a sender was heard, counted on from the read (`agoS` then, `readAt` ms). */
export const agoNow = (agoS: number, readAt: number, now: number) => agoS + Math.max(0, now - readAt) / 1000;

/** A sender with its port: `192.168.1.40:9001`, `[fe80::1]:9001`. */
export const senderText = (address: string, port: number) => (address.includes(":") ? `[${address}]:${port}` : `${address}:${port}`);

/** The marks shown beside a connected sender. */
export function oscMarks(c: Pick<CantorOscClient, "subscriber" | "meters" | "held">): { label: string; hint: string; warn?: boolean }[] {
  const out: { label: string; hint: string; warn?: boolean }[] = [];
  if (c.subscriber) out.push({ label: "subscribed", hint: "It gets every change made on the desk" });
  if (c.meters) out.push({ label: "meters", hint: "It gets the meters too, ten times a second" });
  if (c.held) out.push({ label: "held back", hint: "It asks for more than the desk sends one address a second: some updates wait", warn: true });
  return out;
}

/** "1 message", "12 messages". */
export const messagesText = (n: number) => `${n} ${n === 1 ? "message" : "messages"}`;

/** The status's OSC counts as one key (Control surfaces reads the list again when it changes):
 *  with the refused senders' key, so a new refused sender changes it even once the count stays
 *  at 16. */
export const oscCountKey = (c: CantorOscCount | null | undefined) => (c ? `${c.clients}/${c.subscribers}/${c.refused}/${c.refusedKey}` : "");

/** Control surfaces' edit fields, as typed. */
export interface SurfaceFields {
  mackieOn: boolean;
  mackiePort: string;
  oscOn: boolean;
  oscPort: number;
  allowText: string;
}

/** The edit fields from a read (a Mackie port not set: the first MIDI input that looks like one). */
export function surfaceFields(v: CantorSurfaces): SurfaceFields {
  return {
    mackieOn: !!v.mackie.port,
    mackiePort: v.mackie.port ?? v.midiInputs.find((p) => /mackie|x-touch|mcu|control/i.test(p)) ?? v.midiInputs[0] ?? "",
    oscOn: v.osc.on,
    oscPort: v.osc.port,
    allowText: v.osc.allow.join(", "),
  };
}

/** The fields are as a read wrote them, character for character (nothing typed since; a
 *  half-typed "192.168.1.40, " is a change even though it reads as the same list). */
export const sameFields = (a: SurfaceFields, b: SurfaceFields) =>
  a.mackieOn === b.mackieOn && a.mackiePort === b.mackiePort && a.oscOn === b.oscOn && a.oscPort === b.oscPort && a.allowText === b.allowText;

/** `PUT /cantor/surfaces` allowing `address` too: the settings as read with it added to OSC's
 *  allow list, on that read's `rev` (the server refuses it, `409`, if they changed since), else
 *  why it can't. */
export function allowAddressPut(s: CantorSurfaces, address: string): { put: PutCantorSurfaces } | { problem: string } {
  if (!s.osc.on) return { problem: "OSC is off" };
  if (s.osc.allow.includes(address)) return { problem: `${address} is allowed already` };
  if (s.osc.allow.length >= MAX_OSC_ALLOW) return { problem: `The allow list is full (${MAX_OSC_ALLOW} addresses)` };
  return {
    put: {
      rev: s.rev,
      ...(s.mackie.port ? { mackie: s.mackie.port } : {}),
      osc: { port: s.osc.port, allow: [...s.osc.allow, address] },
    },
  };
}

/** The colours a name can take (the console's strip colours), and none. */
export const COLOURS = ["#3b5ba0", "#2f7d6b", "#8b4fa8", "#b8456b", "#b9772a", "#4a6e8a", "#2e8a86", "#7a5bd6", "#6b6f7a", ""];

/** A row of Desk ▸ names and colours. */
export interface NameRow {
  /** `ch:3`, `aux:1`, `group:2`, `matrix:1`, `fx:4`, `dca:2`, `mute:1`, `main`, `stream`. */
  key: string;
  label: string;
  name: string;
  color: string;
}

export type NameFamily = "channels" | "aux" | "groups" | "matrix" | "fx" | "dca" | "mute" | "masters";

export const NAME_FAMILIES: { id: NameFamily; label: string }[] = [
  { id: "channels", label: "Channels" },
  { id: "aux", label: "Aux" },
  { id: "groups", label: "Groups" },
  { id: "matrix", label: "Matrix" },
  { id: "fx", label: "FX" },
  { id: "dca", label: "DCAs" },
  { id: "mute", label: "Mute groups" },
  { id: "masters", label: "Main & stream" },
];

/** The rows of one family from the desk's state. */
export function nameRows(desk: unknown, family: NameFamily): NameRow[] {
  const s = obj(obj(desk).settings);
  const list = (key: string, prefix: string, dflt: string) =>
    arr(s[key]).map((v, i) => {
      const o = obj(v);
      return { key: `${prefix}:${i + 1}`, label: `${dflt} ${i + 1}`, name: str(o.name), color: str(o.color) };
    });
  switch (family) {
    case "channels":
      return list("channels", "ch", "Ch");
    case "aux":
      return list("aux", "aux", "Aux");
    case "groups":
      return list("groups", "group", "Group");
    case "matrix":
      return list("matrix", "matrix", "Matrix");
    case "fx":
      return list("fx", "fx", "FX");
    case "dca":
      return list("dca", "dca", "DCA");
    case "mute":
      return list("mute_groups", "mute", "Mute group");
    case "masters":
      return [
        { key: "main", label: "Main", name: str(obj(s.main).name), color: str(obj(s.main).color) },
        { key: "stream", label: "Stream", name: str(obj(s.stream).name), color: str(obj(s.stream).color) },
      ];
  }
}

/** The longest strip name (the engine's names are free; the console shows about this much). */
export const MAX_NAME = 32;

/** The command naming or colouring row `key` (`patch`: `{name}` and/or `{color}`). */
export function nameCmd(key: string, patch: { name?: string; color?: string }): CantorCommand {
  const p: Record<string, unknown> = {};
  if (patch.name !== undefined) p.name = patch.name.trim().slice(0, MAX_NAME);
  if (patch.color !== undefined) p.color = patch.color;
  if (key === "main" || key === "stream") return { cmd: "bus", body: { bus: key, ...p } };
  const [kind, n] = key.split(":") as [string, string];
  const i = Number(n);
  switch (kind) {
    case "ch":
      return { cmd: "channel", body: { n: i, ...p } };
    case "aux":
      return { cmd: "bus", body: { bus: i, ...p } };
    case "group":
    case "matrix":
    case "fx":
      return { cmd: kind, body: { [kind]: i, ...p } };
    case "dca":
      return { cmd: "dca", body: { dca: i, ...p } };
    default:
      return { cmd: "mute_group", body: { group: i, ...p } };
  }
}

// ---- Custom layers ----

/** A layer's strips as the app keeps them: `ch:3` / `dca:2`. */
export function stripKeyOf(s: CantorLayerStrip): string {
  return typeof s === "number" ? `ch:${s}` : s;
}

export function stripOfKey(key: string): CantorLayerStrip {
  return key.startsWith("ch:") ? Number(key.slice(3)) : key;
}

/** Layer `l` with strip `key` added at the end, or taken off when it is on it. */
export function toggleStrip(l: CantorLayer, key: string): CantorLayer {
  const keys = l.strips.map(stripKeyOf);
  const next = keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key];
  return { name: l.name, strips: next.map(stripOfKey) };
}

/** The most layers, strips a layer, characters a name (protocol's limits). */
export const MAX_LAYERS = 16;
export const MAX_LAYER_STRIPS = 64;
export const MAX_LAYER_NAME = 32;

/** Why the layers can't be saved (null: fine). */
export function layersProblem(layers: readonly CantorLayer[]): string | null {
  if (layers.length > MAX_LAYERS) return `At most ${MAX_LAYERS} layers.`;
  const names = new Set<string>();
  for (const l of layers) {
    const n = l.name.trim();
    if (!n) return "Every layer needs a name.";
    if ([...n].length > MAX_LAYER_NAME) return `“${n.slice(0, 12)}…”: at most ${MAX_LAYER_NAME} characters.`;
    if (names.has(n.toLowerCase())) return `Two layers are called “${n}”.`;
    names.add(n.toLowerCase());
    if (!l.strips.length) return `“${n}” has no strips: pick some.`;
    if (l.strips.length > MAX_LAYER_STRIPS) return `“${n}”: at most ${MAX_LAYER_STRIPS} strips.`;
  }
  return null;
}

/** Vesper's `layers` command. */
export const layersCmd = (layers: readonly CantorLayer[]): CantorCommand => ({
  cmd: "layers",
  body: { layers: layers.map((l) => ({ name: l.name.trim(), strips: l.strips })) },
});

/** A new layer's name ("Layer 2"). */
export function newLayerName(layers: readonly CantorLayer[]): string {
  for (let i = layers.length + 1; ; i++) if (!layers.some((l) => l.name === `Layer ${i}`)) return `Layer ${i}`;
}

// ---- Inputs & outputs ----

/** A desk input fed now (Identify). */
export interface FedInput {
  input: number;
  label: string;
  /** Through IDN (a transmitter that may identify itself). */
  idn: boolean;
}

export function fedInputs(desk: unknown): FedInput[] {
  return arr(obj(desk).input_sources)
    .map(obj)
    .filter((x) => num(x.input, 0) >= 1 && (x.kind || x.via || x.origin))
    .map((x) => {
      const o = obj(x.origin);
      const device = str(o.device) || str(x.machine) || str(x.via) || "Network";
      const ch = str(o.channel) || (typeof x.via_channel === "number" ? `${x.via_channel}` : "");
      return { input: num(x.input, 0), label: ch ? `${device} · ${ch}` : device, idn: x.kind === "idn" };
    })
    .sort((a, b) => a.input - b.input);
}

/** The engine's identify for a desk input's transmitter. */
export const identifyInputCmd = (input: number): CantorCommand => ({ cmd: "identify_input", body: { input } });

/** The engine's identify for an endpoint's listeners (or one of them). */
export const identifyReceiverCmd = (output: string, receiver?: string): CantorCommand => ({
  cmd: "identify_receiver",
  body: receiver ? { output, receiver } : { output },
});

/** The desk inputs Vesper keeps for its own feeds (talkback microphone, Vesper L/R). */
export const RESERVED_INPUTS = [62, 63, 64];

/** What `addSourceCmd` needs of `GET /cantor/sources`: the desk's receiver, its channels and the
 *  routes onto it. */
export type DeskReceiver = Pick<CantorSources, "receiver" | "inputs" | "routes">;

/** The desk inputs (from 1) free for a route: below the desk receiver's channels, with no route
 *  on them, and not kept for Vesper's own feeds. */
export function freeInputs(rx: DeskReceiver): number[] {
  const routed = new Set(rx.routes.map((r) => r.input));
  const out: number[] = [];
  for (let i = 1; i <= rx.inputs; i++) if (!routed.has(i) && !RESERVED_INPUTS.includes(i)) out.push(i);
  return out;
}

/** The desk inputs a channel plays (`settings.channels[].source`, else its own number). */
export function playedInputs(desk: unknown): Set<number> {
  const out = new Set<number>();
  arr(obj(obj(desk).settings).channels).forEach((c, i) => {
    const src = obj(c).source;
    out.add(typeof src === "number" ? src : i + 1);
  });
  return out;
}

/** A source is on the desk already (a route onto the desk's receiver takes it). */
export function sourceRouted(rx: Pick<CantorSources, "routes">, source: Pick<CantorSource, "name">): boolean {
  return rx.routes.some((r) => r.source === source.name);
}

/**
 * The `route` command putting `source`'s channels onto the first run of free desk inputs of the
 * desk's own receiver (`rx.receiver`, as the engine names it in its routing data), and the
 * inputs used; runs no channel plays are taken first (a new source doesn't start playing on a
 * channel at once), else any free run. `ch` and `tx_ch` count from 0. `error` when the
 * receiver is unknown or no run of that many is free.
 */
export function addSourceCmd(rx: DeskReceiver, source: Pick<CantorSource, "name" | "channels">, played: ReadonlySet<number> = new Set()): { cmd: CantorCommand; first: number } | { error: string } {
  if (!rx.receiver || !rx.inputs) return { error: "The desk's receiver isn't known yet: look again in a moment." };
  const free = new Set(freeInputs(rx));
  const want = Math.max(1, Math.min(source.channels || 1, rx.inputs));
  const runFrom = (avoidPlayed: boolean) => {
    for (let first = 1; first + want - 1 <= rx.inputs; first++) {
      let ok = true;
      for (let k = 0; k < want && ok; k++) ok = free.has(first + k) && !(avoidPlayed && played.has(first + k));
      if (ok) return first;
    }
    return 0;
  };
  const first = runFrom(true) || runFrom(false);
  if (!first) return { error: `No ${want} free desk inputs side by side for ${source.name}.` };
  const changes = Array.from({ length: want }, (_, k) => ({ ch: first - 1 + k, tx: source.name, tx_ch: k }));
  return { cmd: { cmd: "route", body: { receiver: rx.receiver, changes } }, first };
}

/** The `route` command taking `source` off the desk: each desk input it feeds cleared (a change
 *  without `tx`); null when it feeds none. */
export function removeSourceCmd(rx: DeskReceiver, source: Pick<CantorSource, "name">): CantorCommand | null {
  const changes = rx.routes.filter((r) => r.source === source.name).map((r) => ({ ch: r.input - 1 }));
  if (!rx.receiver || !changes.length) return null;
  return { cmd: "route", body: { receiver: rx.receiver, changes } };
}

// ---- Monitoring ----

/** The talkback microphone's channel (0: none), from the desk's talkback setting. */
export function talkbackChannel(desk: unknown): number {
  return num(obj(obj(obj(desk).settings).talkback).channel, 0);
}

/** The aux buses by name (the wedges' picker). */
export function auxNames(desk: unknown): string[] {
  return arr(obj(obj(desk).settings).aux).map((b, i) => str(obj(b).name) || `Aux ${i + 1}`);
}

/** `wedges` with aux `n` ticked or not, sorted. */
export function toggleWedge(wedges: readonly number[], n: number, on: boolean): number[] {
  const set = new Set(wedges);
  if (on) set.add(n);
  else set.delete(n);
  return [...set].sort((a, b) => a - b);
}

// ---- Snapshots ----

export const recallDefaultsCmd = (scope?: CantorRecallScope, fadeS?: number | null): CantorCommand => {
  const body: Record<string, unknown> = {};
  if (scope) body.scope = scope;
  if (fadeS !== undefined) body.fade_s = fadeS === null ? null : Math.min(10, Math.max(0, Math.round(fadeS * 10) / 10));
  return { cmd: "recall_defaults", body };
};

/** The recall scope in words ("Everything", "Channels and outputs"). */
export function scopeText(s: CantorRecallScope): string {
  const parts = [s.channels && "channels", s.buses && "buses", s.outputs && "outputs"].filter((x): x is string => !!x);
  if (parts.length === 3) return "Everything";
  if (!parts.length) return "Nothing (a recall changes nothing)";
  const t = parts.length === 2 ? `${parts[0]} and ${parts[1]}` : parts[0]!;
  return t[0]!.toUpperCase() + t.slice(1);
}

// ---- Engine ----

export type ClockChoice = "auto" | "card" | "site" | "own" | "device";

export const CLOCKS: { value: ClockChoice; label: string; hint: string }[] = [
  { value: "auto", label: "Auto", hint: "Its sound card, else the site's clock, else its own." },
  { value: "card", label: "Sound card", hint: "The desk's sound card." },
  { value: "site", label: "Site clock", hint: "The site's time: desks and devices on it share exact block edges." },
  { value: "own", label: "Own", hint: "The desk's own timer." },
  { value: "device", label: "A device", hint: "An IDN audio device the desk receives (a stage box)." },
];

/** The engine's clock as the state says it. */
export interface ClockView {
  chosen: ClockChoice;
  /** What it follows now (`card`, `device`, `site`, `own`). */
  source: string;
  /** The device named to follow (`HOST (name)`), or "". */
  device: string;
  /** The followed card's or device's rate against its label, ppm. */
  ppm: number | null;
}

export function readClock(desk: unknown): ClockView {
  const d = obj(desk);
  const s = obj(d.settings);
  const c = obj(d.clock);
  const chosen = str(c.chosen) || str(s.clock) || "auto";
  return {
    chosen: (CLOCKS.some((x) => x.value === chosen) ? chosen : "auto") as ClockChoice,
    source: str(c.source),
    device: str(c.device) || str(s.clock_device),
    ppm: typeof c.ppm === "number" && Number.isFinite(c.ppm) ? c.ppm : null,
  };
}

/** The devices the clock can follow: the IDN transmitters feeding the desk. */
export function clockDevices(desk: unknown): string[] {
  const out = new Set<string>();
  for (const x of arr(obj(desk).input_sources).map(obj)) {
    const via = str(x.via);
    // Not a phones' talkback (IDN Voice) channel: it has no steady clock.
    if (via && (x.kind === "idn" || x.kind === undefined) && !/\(Voice\b/.test(via)) out.add(via);
  }
  return [...out].sort();
}

/** The `desk` command for a clock choice (a device needs its name). */
export function clockCmd(choice: ClockChoice, device?: string): CantorCommand | null {
  if (choice === "device") return device ? { cmd: "desk", body: { clock: "device", clock_device: device } } : null;
  return { cmd: "desk", body: { clock: choice } };
}

/** The block sizes (protocol's `CANTOR_BLOCKS`) and what each costs, at 48 kHz. */
export const BLOCKS = [32, 64, 128, 256] as const;

export function blockText(samples: number, rate = 48000): string {
  return `${samples} samples · ${((samples / rate) * 1000).toFixed(2)} ms`;
}
