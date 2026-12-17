// The Routing page's view of the desk (CantorRouting): the engine's own state JSON
// (`CantorState.desk`) read defensively into the Inputs tab (the desk's channels against the
// inputs they can play, grouped by where the sound comes from: each IDN device, Local, Phones
// talk) and the Mixes tab (the desk's buses against the named output endpoints, many to many,
// with each endpoint's listeners and delay), and the engine's commands each change makes. Pure
// (unit tested).

import type { CantorCommand } from "$protocol";
import { busPlace, lufsKey } from "../console/meters";

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);

/** The desk inputs Vesper feeds in process (protocol: `CANTOR_TALKBACK_INPUT`, `CANTOR_VESPER_INPUT`). */
export const TALKBACK_INPUT = 62;
export const VESPER_INPUT = 63;
const LOCAL_INPUTS = [TALKBACK_INPUT, VESPER_INPUT, VESPER_INPUT + 1];

/** A column's width in the Inputs tab: a group of one or two columns is wider, so its name fits. */
export function colWidth(groupSize: number): number {
  return groupSize === 1 ? 84 : groupSize === 2 ? 44 : 30;
}

/** Where a desk input's sound comes from, for the Inputs tab's columns. */
export interface InputCol {
  /** The desk input, from 1. */
  input: number;
  /** Its short label in the column head ("Mic 5", "In 3", "L"). */
  short: string;
  /** In words, whole ("Stage box A · Mic 5"). */
  label: string;
  /** Who is talking on it now (a phones' talkback channel). */
  talkers?: string[];
}

/** A group of columns: one device, Local (this server's own feeds), Phones talk, or Not routed. */
export interface InputGroup {
  id: string;
  name: string;
  kind: "device" | "local" | "phones" | "unrouted";
  inputs: InputCol[];
}

/** A channel row. */
export interface ChannelRow {
  n: number;
  name: string;
  color: string;
  /** The desk input it plays. */
  input: number;
  /** In the IEM flow. */
  iem: boolean;
  /** Not on the desk (parked). */
  parked: boolean;
  /** The second of a stereo pair (follows the first's settings). */
  pairSecond: boolean;
}

/** The Inputs tab. */
export interface InputsView {
  groups: InputGroup[];
  rows: ChannelRow[];
}

/** The Inputs tab from the desk's state. `inputsWanted`: inputs to show although nothing feeds
 *  them (a channel plays them). */
export function readInputs(desk: unknown): InputsView {
  const d = obj(desk);
  const s = obj(d.settings);
  const sources = arr(d.input_sources).map(obj);
  const byInput = new Map<number, Obj>();
  for (const x of sources) byInput.set(num(x.input, 0), x);
  const active = arr(d.active);
  const chans = arr(s.channels).map(obj);
  const rows: ChannelRow[] = chans.map((c, i) => {
    const n = i + 1;
    const prev = i > 0 ? chans[i - 1]! : {};
    return {
      n,
      name: str(c.name) || `Ch ${n}`,
      color: str(c.color),
      input: num(c.source, n),
      iem: c.iem === true,
      parked: active[i] === false || c.shown === false,
      pairSecond: n % 2 === 0 && prev.link === true,
    };
  });

  const groups = new Map<string, InputGroup>();
  const group = (id: string, name: string, kind: InputGroup["kind"]) => {
    let g = groups.get(id);
    if (!g) {
      g = { id, name, kind, inputs: [] };
      groups.set(id, g);
    }
    return g;
  };
  const fed = new Set<number>();
  for (const x of sources) {
    const input = num(x.input, 0);
    // Vesper's own feeds are Local's (below), whatever the engine calls them.
    if (input < 1 || LOCAL_INPUTS.includes(input) || x.kind === null || (!x.kind && !x.via && !x.origin)) continue;
    const origin = obj(x.origin);
    const via = str(x.via);
    const talkers = Array.isArray(x.talkers) ? x.talkers.filter((t): t is string => typeof t === "string") : undefined;
    const ch = str(origin.channel) || (typeof x.via_channel === "number" ? `${x.via_channel}` : `In ${input}`);
    const device = str(origin.device) || str(x.machine) || via || "Network";
    const col: InputCol = { input, short: ch, label: `${device} · ${ch}`, ...(talkers ? { talkers } : {}) };
    if (talkers !== undefined || /\(Voice\b/.test(via)) {
      const voice = /\(([^)]*)\)\s*$/.exec(via)?.[1] ?? ch;
      group("phones", "Phones talk", "phones").inputs.push({ ...col, short: voice, label: `Phones talk · ${voice}` });
    } else group(`dev:${device}`, device, "device").inputs.push(col);
    fed.add(input);
  }
  // This server's own feeds: Vesper's program sound and the PC's talkback microphone.
  const local = group("local", "Local", "local");
  local.inputs.push(
    { input: TALKBACK_INPUT, short: "Talk mic", label: "This PC · talkback microphone" },
    { input: VESPER_INPUT, short: "Vesper L", label: "Vesper · program L" },
    { input: VESPER_INPUT + 1, short: "Vesper R", label: "Vesper · program R" },
  );
  for (const i of [TALKBACK_INPUT, VESPER_INPUT, VESPER_INPUT + 1]) fed.add(i);
  // Inputs a channel plays that nothing feeds now.
  const loose = [...new Set(rows.map((r) => r.input))].filter((i) => !fed.has(i)).sort((a, b) => a - b);
  if (loose.length) group("unrouted", "Not routed", "unrouted").inputs.push(...loose.map((input) => ({ input, short: `In ${input}`, label: `Desk input ${input} · nothing routed` })));

  const order = (g: InputGroup) => (g.kind === "device" ? 0 : g.kind === "local" ? 1 : g.kind === "phones" ? 2 : 3);
  const out = [...groups.values()].filter((g) => g.inputs.length);
  for (const g of out) g.inputs.sort((a, b) => a.input - b.input);
  out.sort((a, b) => order(a) - order(b) || (a.inputs[0]?.input ?? 0) - (b.inputs[0]?.input ?? 0));
  return { groups: out, rows };
}

/** The input's words for a row ("Stage box A · Mic 5", "Desk input 40"). */
export function inputLabel(v: InputsView, input: number): string {
  for (const g of v.groups) for (const c of g.inputs) if (c.input === input) return c.label;
  return `Desk input ${input}`;
}

/** Channel `n` plays desk input `input`. */
export const sourceCmd = (n: number, input: number): CantorCommand => ({ cmd: "channel", body: { n, source: input } });

/** Channel `n` in the IEM flow or out of it. */
export const iemCmd = (n: number, on: boolean): CantorCommand => ({ cmd: "channel", body: { n, iem: on } });

// ---- Mixes ▸ outputs ----

/** A bus row of the Mixes tab. */
export interface BusRow {
  /** `main`, `aux:3`, `group:1`, `matrix:2`, `fx:1`, `stream`, `headphones` (the server's `busSources` keys). */
  id: string;
  name: string;
  family: "Main" | "Aux" | "Group" | "Matrix" | "FX" | "Stream" | "Headphones";
  /** Its place in the meters' per-bus lists (`busPlace`). */
  place: number;
  /** Its loudness is metered: main and the stream bus always, another bus with its `loudness` on. */
  metered: boolean;
}

/** Someone listening to an output. */
export interface Listener {
  name: string;
  /** `program`, `sound_card`, `asio_driver`, `network_device`, `desk`, `switcher`, `other`. */
  kind: string;
  transport: string;
}

/** A named output endpoint. */
export interface EndpointView {
  id: string;
  name: string;
  /** The desk outputs it carries, from 1. */
  outputs: number[];
  /** Its name on the network (`HOST (Cantor Lobby)`), once published. */
  source: string;
  listeners: Listener[];
  /** Its outputs' delay, ms (the first output's; `mixedDelay` when they differ). */
  delay: number;
  mixedDelay: boolean;
  /** The bus rows it carries (any of its outputs patched to one of the bus's sources). */
  buses: string[];
  /** Who else hears its outputs, so a delay there is theirs too: other endpoints sharing one
   *  of them, by name, and `DESK_OUTPUT` when it holds the only output carrying a bus (the desk's
   *  own output hears that bus there). */
  sharedWith: string[];
  /** It holds the only output carrying one of its buses: its delay delays the desk's own
   *  output too. */
  sharesDesk: boolean;
}

/** The desk's own output in `sharedWith`. */
export const DESK_OUTPUT = "the desk's own output";

/** The Mixes tab. */
export interface MixesView {
  buses: BusRow[];
  endpoints: EndpointView[];
  /** The desk outputs' patch (`bus:J`, `pre:N`, …; "" free), from output 1. */
  patch: string[];
  /** Listeners of the desk's own output (all its outputs). */
  deskListeners: Listener[];
}

const listenersOf = (v: unknown): Listener[] =>
  arr(v).map((l) => {
    const o = obj(l);
    return { name: str(o.name) || "Someone", kind: str(o.kind, "other"), transport: str(o.transport) };
  });

/** The kind of listener in words. */
export function listenerKind(kind: string): string {
  return (
    ({ program: "Program", sound_card: "Sound card", asio_driver: "ASIO", network_device: "Network device", desk: "Desk", switcher: "Switcher" } as Record<string, string>)[kind] ??
    "Other"
  );
}

/** The Mixes tab from the desk's state and the server's `busSources`. */
export function readMixes(desk: unknown, busSources: Record<string, string[]>): MixesView {
  const d = obj(desk);
  const s = obj(d.settings);
  const patch = arr(s.outputs).map((o) => str(o));
  const delays = arr(s.output_delay).map((v) => num(v, 0));
  const name = (v: unknown, dflt: string) => str(obj(v).name) || dflt;
  const metered = (v: unknown) => obj(v).loudness === true;
  const buses: BusRow[] = [{ id: "main", name: name(s.main, "Main"), family: "Main", place: 0, metered: true }];
  arr(s.aux).forEach((b, i) => buses.push({ id: `aux:${i + 1}`, name: name(b, `Aux ${i + 1}`), family: "Aux", place: busPlace("aux", i + 1) ?? -1, metered: metered(b) }));
  arr(s.groups).forEach((b, i) => buses.push({ id: `group:${i + 1}`, name: name(b, `Group ${i + 1}`), family: "Group", place: busPlace("group", i + 1) ?? -1, metered: metered(b) }));
  arr(s.matrix).forEach((b, i) => buses.push({ id: `matrix:${i + 1}`, name: name(b, `Matrix ${i + 1}`), family: "Matrix", place: busPlace("matrix", i + 1) ?? -1, metered: metered(b) }));
  arr(s.fx).forEach((b, i) => buses.push({ id: `fx:${i + 1}`, name: name(b, `FX ${i + 1}`), family: "FX", place: busPlace("fx", i + 1) ?? -1, metered: metered(b) }));
  buses.push({ id: "stream", name: name(s.stream, "Stream"), family: "Stream", place: 41, metered: true });
  buses.push({ id: "headphones", name: name(s.monitor, "Headphones"), family: "Headphones", place: 42, metered: metered(s.monitor) });
  const shown = buses.filter((b) => b.id in busSources);

  const published = new Map(arr(d.endpoints).map((e) => [str(obj(e).id), obj(e)]));
  const listeners = obj(d.listeners);
  const raw = arr(s.endpoints).map(obj).filter((e) => str(e.id));
  const endpoints: EndpointView[] = raw.map((e) => {
    const id = str(e.id);
    const outputs = arr(e.outputs).filter((o): o is number => typeof o === "number" && o >= 1);
    const ds = outputs.map((o) => delays[o - 1] ?? 0);
    const carried = new Set(outputs.map((o) => patch[o - 1] ?? "").filter((p) => p));
    return {
      id,
      name: str(e.name) || id,
      outputs,
      source: str(published.get(id)?.source),
      listeners: listenersOf(listeners[id]),
      delay: ds[0] ?? 0,
      mixedDelay: ds.some((x) => Math.abs(x - (ds[0] ?? 0)) > 0.05),
      buses: shown.filter((b) => (busSources[b.id] ?? []).some((src) => carried.has(src))).map((b) => b.id),
      sharedWith: [],
      sharesDesk: false,
    };
  });
  for (const e of endpoints) {
    // The desk's own output hears each bus at the outputs carrying it: an endpoint holding the
    // only ones (no other output carries the same source) shares them with it.
    e.sharesDesk = e.outputs.some((o) => {
      const src = patch[o - 1] ?? "";
      return !!src && !patch.some((p, i) => p === src && !e.outputs.includes(i + 1));
    });
    e.sharedWith = endpoints.filter((o) => o !== e && o.outputs.some((x) => e.outputs.includes(x))).map((o) => o.name);
    if (e.sharesDesk) e.sharedWith.push(DESK_OUTPUT);
  }
  return { buses: shown, endpoints, patch, deskListeners: listenersOf(listeners.desk) };
}

/**
 * Where a bus (its patch sources `srcs`) goes for an endpoint, at `delay` ms: patched onto free
 * desk outputs (from the last; not patched, in no endpoint) so the endpoint has outputs of its own
 * (its delay its own); with none free, the outputs already carrying the bus, shared (with the desk's
 * own output and whoever else hears them: `readMixes`' `sharedWith`).
 */
function placeBus(m: MixesView, srcs: readonly string[], delay: number): { outputs: number[]; cmds: CantorCommand[] } | { error: string } {
  const used = new Set(m.endpoints.flatMap((x) => x.outputs));
  const free: number[] = [];
  for (let o = m.patch.length; o >= 1 && free.length < srcs.length; o--) if (!m.patch[o - 1] && !used.has(o)) free.unshift(o);
  if (free.length === srcs.length) {
    return { outputs: free, cmds: srcs.map((src, i) => ({ cmd: "output", body: { out: free[i]!, source: src, delay } })) };
  }
  const outs = srcs.map((src) => m.patch.indexOf(src) + 1).filter((o) => o >= 1);
  if (outs.length !== srcs.length) return { error: "No free desk outputs left for that bus: take another bus off an output first." };
  return { outputs: outs, cmds: [] };
}

/**
 * The commands that make endpoint `e` carry bus `bus` (`on`) or stop carrying it. On: the bus
 * is patched onto free desk outputs (from the last) so the endpoint has outputs of its own (its
 * delay its own); with none free, the outputs already carrying the bus are shared. Off: the
 * outputs carrying the bus leave the endpoint (the patch stays; the desk's own output still
 * has them). `null`: nothing to do, or no desk output can carry it (`error` says why).
 */
export function carryCmds(m: MixesView, busSources: Record<string, string[]>, e: EndpointView, bus: string, on: boolean): { cmds: CantorCommand[] } | { error: string } | null {
  const srcs = busSources[bus] ?? [];
  if (!srcs.length) return { error: "That bus can't go to an output." };
  const carrying = (o: number) => srcs.includes(m.patch[o - 1] ?? "");
  if (!on) {
    const keep = e.outputs.filter((o) => !carrying(o));
    return keep.length === e.outputs.length ? null : { cmds: [{ cmd: "endpoint", body: { id: e.id, outputs: keep } }] };
  }
  if (e.outputs.some(carrying)) return null;
  const placed = placeBus(m, srcs, e.delay);
  if ("error" in placed) return placed;
  return { cmds: [...placed.cmds, { cmd: "endpoint", body: { id: e.id, outputs: [...e.outputs, ...placed.outputs] } }] };
}

/** The longest output delay, ms (the engine's limit). */
export const MAX_DELAY_MS = 500;

/** Sets every output of endpoint `e` to `ms` (0–500, whole ms). */
export function delayCmds(e: Pick<EndpointView, "outputs">, ms: number): CantorCommand[] {
  const d = Math.round(Math.min(MAX_DELAY_MS, Math.max(0, Number.isFinite(ms) ? ms : 0)));
  return e.outputs.map((out) => ({ cmd: "output", body: { out, delay: d } }));
}

/** The longest endpoint name (the engine's limit). */
export const MAX_ENDPOINT_NAME = 40;

/** An endpoint name checked: trimmed, 1–40 characters, not another endpoint's (null: fine). */
export function endpointNameProblem(name: string, others: readonly string[]): string | null {
  const n = name.trim();
  if (!n) return "Give it a name.";
  if ([...n].length > MAX_ENDPOINT_NAME) return `At most ${MAX_ENDPOINT_NAME} characters.`;
  if (others.some((o) => o.toLowerCase() === n.toLowerCase())) return "Another output has that name.";
  if (n.toUpperCase() === "IEM") return "IEM is the in-ear flow's own name.";
  return null;
}

/** Adds an endpoint carrying `bus` (null: no outputs yet) on free desk outputs of its own, as
 *  `carryCmds` places a bus (no delay); with none free, on the outputs already carrying it
 *  (shared); with neither, with no outputs. */
export function addEndpointCmds(m: MixesView, busSources: Record<string, string[]>, name: string, bus: string | null): CantorCommand[] {
  const srcs = bus ? (busSources[bus] ?? []) : [];
  const placed = srcs.length ? placeBus(m, srcs, 0) : { outputs: [], cmds: [] };
  const { outputs, cmds } = "error" in placed ? { outputs: [], cmds: [] } : placed;
  return [...cmds, { cmd: "endpoint_add", body: { name: name.trim(), outputs } }];
}

/** The meters key of an endpoint's level: its first output's bus channel (`out:J`), or null. */
export function endpointMeterKey(m: Pick<MixesView, "patch">, e: Pick<EndpointView, "outputs">): string | null {
  for (const o of e.outputs) {
    const p = /^bus:(\d+)$/.exec(m.patch[o - 1] ?? "");
    if (p) return `out:${p[1]}`;
  }
  return null;
}

/** The loudness read-outs an endpoint shows: the short-term LUFS (the meters' `bus_lufs`) of
 *  each bus it carries whose loudness is metered (main and the stream bus always, another bus
 *  with Loudness on in its editor). One read-out says "LUFS"; with more, each but main's names
 *  its bus. Other endpoints show peak alone. */
export function endpointLoudness(e: Pick<EndpointView, "buses">, buses: readonly Pick<BusRow, "id" | "name" | "place" | "metered">[]): { key: string; label: string; title: string }[] {
  const shown = buses.filter((b) => b.metered && b.place >= 0 && e.buses.includes(b.id));
  return shown.map((b) => ({
    key: lufsKey(b.place, 1),
    label: shown.length === 1 || b.id === "main" ? "LUFS" : `LUFS ${b.name}`,
    title: `${b.id === "main" ? "The main mix" : b.name}'s short-term loudness`,
  }));
}

/** dB as a short read-out ("−12.4", "−∞"). */
export function dbText(v: number): string {
  if (!Number.isFinite(v) || v <= -99) return "−∞";
  return (v < 0 ? "−" : "") + Math.abs(v).toFixed(1);
}

/** The IEM flow panel: the channels in the flow (by name), the phones listening and the wired
 *  listeners of its own output. */
export interface IemView {
  channels: string[];
  phones: number;
  mixes: number;
}

export function readIem(desk: unknown): IemView {
  const d = obj(desk);
  const s = obj(d.settings);
  const chans = arr(s.channels).map(obj);
  const channels = chans.map((c, i) => (c.iem === true ? str(c.name) || `Ch ${i + 1}` : null)).filter((x): x is string => x !== null);
  const iem = obj(d.iem);
  return { channels, phones: arr(iem.phones).length, mixes: arr(s.iem_mixes).length };
}
