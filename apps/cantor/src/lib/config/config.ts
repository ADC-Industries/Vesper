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
// - Engine: the clock and the block size ("Apply & restart audio"), the output limiter (off until
//   a person turns it on), how long the desk waits for sound from the network, and what the
//   plugins cost (`../console/pluginLoad`).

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
  { id: "engine", label: "Engine", hint: "Clock, block size, limiter, network, plugins" },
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

/** The clock the desk goes by, as the state says it. Nobody chooses it: the site's clock leads,
 *  else the input card, else the machine's own. */
export interface ClockView {
  text: string;
  hint: string;
}

export function readClock(desk: unknown): ClockView {
  const c = obj(obj(desk).clock);
  // `source`: what paces the desk; `in_use`: the site's clock now, or as it was last heard.
  if (c.in_use === "held") {
    const s = typeof c.held_s === "number" && Number.isFinite(c.held_s) ? ` for ${Math.round(c.held_s)} s` : "";
    return { text: `The site's clock, held${s}`, hint: "The IDN Node isn't giving the site's clock right now. The desk goes on by the last one it heard: nothing is interrupted." };
  }
  switch (str(c.source)) {
    case "site":
      return { text: "The site's clock", hint: "Desks and devices on the site share it, so their sound lines up." };
    case "card":
      return { text: "The input sound card", hint: "There is no site clock now, so the desk follows its input card." };
    case "own":
      return { text: "This server's own clock", hint: "There is no site clock and no input card now." };
    default:
      return { text: "—", hint: "" };
  }
}

/** The block sizes (protocol's `CANTOR_BLOCKS`) and what each costs, at 48 kHz. */
export const BLOCKS = [32, 64, 128, 256] as const;

export function blockText(samples: number, rate = 48000): string {
  return `${samples} samples · ${((samples / rate) * 1000).toFixed(2)} ms`;
}

// ---- Engine: the output limiter ----

/** The lowest ceiling of the output limiter, dBFS (protocol's `OUTPUT_LIMITER_MIN_DB`); the
 *  highest is 0. */
export const LIMITER_MIN_DB = -24;

/** The `output_limiter` command: on or off, and its ceiling (kept in range, to 0.1 dB). */
export function outputLimiterCmd(change: { on?: boolean; ceilingDb?: number }): CantorCommand {
  const body: Record<string, unknown> = {};
  if (change.on !== undefined) body.on = change.on;
  if (change.ceilingDb !== undefined) body.ceiling_db = Math.min(0, Math.max(LIMITER_MIN_DB, Math.round(change.ceilingDb * 10) / 10));
  return { cmd: "output_limiter", body };
}

// ---- Engine: the wait for the network ----

/** How the desk waits for sound from the network. `auto`: as long as each source needs.
 *  `ceiling`: the same, but never longer than `ms`. `fixed`: always `ms` (Vesper doesn't offer
 *  it; a desk set so elsewhere is shown as it is). */
export interface NetWait {
  mode: "auto" | "ceiling" | "fixed";
  ms: number;
}

/** What "Never later than" starts with, ms, and the most it takes. */
export const NET_WAIT_START_MS = 20;
export const NET_WAIT_MAX_MS = 1000;

export function readNetWait(desk: unknown): NetWait {
  const s = obj(obj(desk).settings);
  const mode = s.net_wait === "ceiling" || s.net_wait === "fixed" ? s.net_wait : "auto";
  return { mode, ms: num(s.net_wait_ms, NET_WAIT_START_MS) };
}

export function netWaitCmd(mode: "auto" | "ceiling", ms = NET_WAIT_START_MS): CantorCommand {
  if (mode === "auto") return { cmd: "desk", body: { net_wait: "auto" } };
  return { cmd: "desk", body: { net_wait: "ceiling", net_wait_ms: Math.min(NET_WAIT_MAX_MS, Math.max(0, Math.round(ms))) } };
}

/** The network sources that need a longer wait than the one set (`lanes`: `wait_needs_ms` over
 *  `wait_set_ms`; the desk leaves both out while the wait is enough). */
export function shortWaits(desk: unknown): { name: string; needsMs: number }[] {
  return arr(obj(desk).lanes).flatMap((l) => {
    const o = obj(l);
    const needs = num(o.wait_needs_ms, 0);
    if (needs <= num(o.wait_set_ms, Infinity)) return [];
    return [{ name: str(o.tx) || str(o.feed) || "A source", needsMs: Math.ceil(needs) }];
  });
}

/** The sources whose wait is too short, in one line (empty: none). */
export function shortWaitText(short: readonly { name: string; needsMs: number }[]): string {
  if (!short.length) return "";
  const list = short.map((s) => `${s.name} needs ${s.needsMs} ms`);
  return `Too short, so sound drops out: ${list.join(", ")}.`;
}

// ---- Engine: where sound was lost ----

/** One place the sound goes through: what was lost there, and how long it takes. */
export interface SoundPlace {
  key: string;
  name: string;
  /** What was lost, in words; empty: nothing. */
  lost: string;
  /** How long it waits or takes, in words; empty: not told. */
  wait: string;
}

const msWords = (ms: number): string => (ms < 10 ? `${Math.round(ms * 10) / 10} ms` : ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`);
const sentence = (parts: readonly string[]): string => { const s = parts.join(", "); return s && `${s[0]!.toUpperCase()}${s.slice(1)}`; };
const timesWords = (n: number): string => (n === 1 ? "once" : n === 2 ? "twice" : `${n} times`);

/**
 * Where sound was lost, from the desk's state: each network source (`lanes`), the sound card the
 * desk plays to (`latency.card_out`; absent without one) and the in-ears (`iem.late_frames`; only
 * while a pack listens or some were late). Places that lost something come first, the order kept
 * otherwise. What the desk doesn't tell is left out.
 */
export function soundPlaces(desk: unknown): SoundPlace[] {
  const d = obj(desk);
  const rate = num(d.rate, 48000) || 48000;
  const missing = (o: Obj): string[] => {
    const n = num(o.missing_samples, 0);
    return n > 0 ? [`${msWords(Math.max(0.1, (n / rate) * 1000))} of sound missing`] : [];
  };
  const places: SoundPlace[] = arr(d.lanes).flatMap((l, i) => {
    if (!isObj(l)) return [];
    const name = str(l.tx) || str(l.feed) || str(l.source) || "A source";
    const dead = num(l.dead_moments, 0);
    const lost = [...missing(l), ...(dead > 0 ? [`its network stood still ${timesWords(dead)}, for ${msWords(num(l.longest_dead_ms, 0))} at most`] : [])];
    const wait = typeof l.net_ms === "number" ? `waits ${msWords(l.net_ms)}` : "";
    return [{ key: `lane ${i} ${name}`, name, lost: sentence(lost), wait }];
  });
  const latency = obj(d.latency);
  if (isObj(latency.card_out)) {
    const c = latency.card_out;
    const stalls = num(c.stalls, 0);
    const faults = num(c.faults, 0);
    const lost = [
      ...missing(c),
      ...(faults > 0 ? [`it ran empty or was opened again ${timesWords(faults)}`] : []),
      ...(stalls > 0 ? [`it stood still ${timesWords(stalls)}`] : []),
    ];
    const wait = typeof latency.to_card_ms === "number" ? `heard after ${msWords(latency.to_card_ms)}` : "";
    places.push({ key: "card", name: "The desk's sound card", lost: sentence(lost), wait });
  }
  const iem = obj(d.iem);
  const late = num(iem.late_frames, 0);
  if (late > 0 || (typeof iem.late_frames === "number" && arr(iem.phones).length))
    places.push({ key: "iem", name: "In-ears", lost: late > 0 ? `The desk sent ${late === 1 ? "one packet" : `${late} packets`} late` : "", wait: "" });
  return [...places.filter((p) => p.lost), ...places.filter((p) => !p.lost)];
}
