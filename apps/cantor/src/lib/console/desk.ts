// The console's view of the desk: the engine's own state JSON (`CantorState.desk`, IDN's
// `idn-mixer` state: `settings`, `strips`, `snapshot`, …) read defensively into what the
// Console page draws. Pure (unit tested); a missing or odd field reads as its default.

import { OFF_DB } from "./law";
import { busPlace } from "./meters";
import { type FeedbackMode, type Starter, feedbackMode, readStarters } from "./live";

/** One EQ band as the engine keeps it. */
export interface EqBand {
  on: boolean;
  /** `low_shelf`, `peak`, `high_shelf`, `high_pass`, `low_pass`, `notch`, `veq`. */
  shape: string;
  freq: number;
  gain: number;
  q: number;
}

/** What a strip's EQ thumbnail draws. */
export interface EqView {
  on: boolean;
  bands: EqBand[];
  /** The high-pass (low cut), Hz; 0: off. */
  hpf: number;
  /** The low-pass (high cut), Hz; 0: off. */
  lpf: number;
}

/** A send's level and whether it is on. */
export interface SendView {
  on: boolean;
  /** dB. */
  level: number;
}

/** An input channel. */
export interface ChannelView {
  /** From 1. */
  n: number;
  name: string;
  /** `#rrggbb`, or "" (none). */
  color: string;
  fader: number;
  mute: boolean;
  /** −1 … +1. */
  pan: number;
  solo: boolean;
  /** A stereo pair's first (odd) or second (even) channel. */
  linked: boolean;
  /** Not on the desk (parked). */
  parked: boolean;
  phantom: boolean;
  gate: boolean;
  /** The compressor, limiter or de-esser is on. */
  dyn: boolean;
  /** Any send to an FX bus is on. */
  fx: boolean;
  iem: boolean;
  eq: EqView;
  /** Sends to the aux buses (1–16), in order. */
  sends: SendView[];
  /** Sends to the FX buses (1–8), in order. */
  fxSends: SendView[];
  /** The send to the stream bus. */
  stream: SendView;
  /** In the mute groups (1–8). */
  muteGroups: boolean[];
  /** Where its sound comes from, in words ("Stage box · input 3"), when the desk says. */
  source: string;
  /** Recall safe: a snapshot's recall leaves it as it is. */
  safe: boolean;
  /** In the auto-mix (shares its level with the other open speech microphones). */
  automix: boolean;
  /** Its weight in the auto-mix, dB (−12 … +12). */
  automixWeight: number;
  /** The camera it follows (audio follows video), by name; "" : none. */
  follows: string;
}

/** A bus's kind on the console. */
export type BusKind = "main" | "aux" | "group" | "matrix" | "fx" | "stream" | "headphones";

/** A bus strip. */
export interface BusView {
  kind: BusKind;
  /** From 1 within its kind (1 for main, stream and the headphones). */
  index: number;
  name: string;
  color: string;
  fader: number;
  mute: boolean;
  eq: EqView;
  /** Its two meter rows in the meters' `out` section (left, right), when the desk says. */
  meter: [number, number] | null;
  /** Its place in the meters' per-bus lists (`bus_gr`, `bus_late`: `busPlace`). */
  grRow: number | null;
  /** The desk outputs (from 1) it is patched to. */
  outputs: number[];
  /** Heard on the headphones while on. */
  listen: boolean;
  /** An FX bus's effect (`reverb`, `delay`, `chorus`, `none`). */
  effect?: string;
  /** Recall safe: a snapshot's recall leaves it as it is. */
  safe: boolean;
  /** What the desk does about feedback on it. */
  feedback: FeedbackMode;
}

/** A DCA. */
export interface DcaView {
  index: number;
  name: string;
  color: string;
  fader: number;
  mute: boolean;
  /** The member channels (from 1). */
  members: number[];
}

/** A mute group. */
export interface MuteGroupView {
  index: number;
  name: string;
  on: boolean;
}

/** A custom fader layer (Config's; channels from 1 and DCAs). */
export interface CustomLayer {
  name: string;
  strips: StripRef[];
}

/** A strip on a layer. */
export type StripRef = { kind: "channel"; n: number } | { kind: "dca"; n: number };

/** The desk as the Console draws it. */
export interface DeskView {
  channels: ChannelView[];
  main: BusView;
  stream: BusView;
  headphones: BusView;
  aux: BusView[];
  groups: BusView[];
  matrix: BusView[];
  fx: BusView[];
  dcas: DcaView[];
  muteGroups: MuteGroupView[];
  /** Solo is heard after the fader (AFL) instead of before it (PFL). */
  soloAfl: boolean;
  anySolo: boolean;
  /** The snapshot last saved or recalled, and whether the desk changed since. */
  snapshot: { name: string; changed: boolean } | null;
  snapshots: string[];
  /** Custom layers, when the desk or Vesper keeps any. */
  layers: CustomLayer[];
  /** The stage boxes and other machines its inputs come from, by name. */
  sources: string[];
  /** In-ear monitoring: the channels in the flow and the phones listening. */
  iem: { channels: number; phones: number };
  /** The DSP's load, %. */
  dspPercent?: number;
  /** The engine's talkback (the desk's own, not the PC's): on. */
  talkback: boolean;
  /** The auto-mix is on. */
  automix: boolean;
  /** The starters the desk offers. */
  starters: Starter[];
}

type Obj = Record<string, unknown>;

const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const bool = (v: unknown): boolean => v === true;

/** The desk's bus counts (IDN: 16 aux, 8 groups, 8 matrix, 8 FX, 16 DCAs, 8 mute groups). */
export const COUNTS = { aux: 16, group: 8, matrix: 8, fx: 8, dca: 16, muteGroups: 8 } as const;

function eqOf(o: Obj): EqView {
  return {
    on: o.eq_on !== false,
    bands: arr(o.eq).map((b) => {
      const x = obj(b);
      return { on: x.on !== false, shape: str(x.shape, "peak"), freq: num(x.freq, 1000), gain: num(x.gain, 0), q: num(x.q, 0.707) };
    }),
    hpf: num(o.hpf, 0),
    lpf: num(o.lpf, 0),
  };
}

function sendOf(v: unknown): SendView {
  const x = obj(v);
  return { on: bool(x.on), level: num(x.level, 0) };
}

const BUS_NAMES: Record<BusKind, string> = {
  main: "Main",
  aux: "Aux",
  group: "Group",
  matrix: "Matrix",
  fx: "FX",
  stream: "Stream",
  headphones: "Headphones",
};

/** The default name of bus `index` of `kind` ("Aux 3", "Main"). */
export function busDefaultName(kind: BusKind, index: number): string {
  return kind === "main" || kind === "stream" || kind === "headphones" ? BUS_NAMES[kind] : `${BUS_NAMES[kind]} ${index}`;
}

/** The strips' meter places by bus kind and index (`strips[]` entries with `kind`, `index`, `meter`). */
function stripPlaces(strips: unknown[]): Map<string, { out: [number, number] | null; outputs: number[] }> {
  const m = new Map<string, { out: [number, number] | null; outputs: number[] }>();
  for (const s of strips) {
    const x = obj(s);
    const kind = str(x.kind);
    if (!kind || kind === "channel" || kind === "dca") continue;
    const meter = obj(x.meter);
    const out = arr(meter.out).filter((v): v is number => typeof v === "number");
    m.set(`${kind}:${num(x.index, 1)}`, {
      out: out.length >= 2 ? [out[0]!, out[1]!] : out.length === 1 ? [out[0]!, out[0]!] : null,
      outputs: arr(x.outputs).filter((v): v is number => typeof v === "number"),
    });
  }
  return m;
}

function busOf(kind: BusKind, index: number, v: unknown, places: ReturnType<typeof stripPlaces>): BusView {
  const o = obj(v);
  const p = places.get(`${kind}:${index}`);
  const effect = kind === "fx" ? str(obj(o.effect).kind, "none") : undefined;
  return {
    kind,
    index,
    name: str(o.name) || busDefaultName(kind, index),
    color: str(o.color),
    fader: num(o.fader, 0),
    mute: bool(o.mute),
    eq: eqOf(o),
    meter: p?.out ?? null,
    grRow: busPlace(kind, index),
    outputs: p?.outputs ?? [],
    listen: bool(o.listen),
    safe: bool(o.safe),
    feedback: feedbackMode(o.feedback, kind),
    ...(effect !== undefined ? { effect } : {}),
  };
}

/** A custom layer's strips from Config's list: channel numbers, or `"dca:N"` / `{dca: N}`. */
export function readLayers(v: unknown): CustomLayer[] {
  const out: CustomLayer[] = [];
  for (const l of arr(v)) {
    const o = obj(l);
    const name = str(o.name).trim();
    const strips: StripRef[] = [];
    for (const s of arr(o.strips ?? o.channels)) {
      if (typeof s === "number" && Number.isInteger(s) && s > 0) strips.push({ kind: "channel", n: s });
      else if (typeof s === "string") {
        const m = /^(dca|ch|channel):?\s*(\d+)$/i.exec(s.trim());
        if (m) strips.push({ kind: m[1]!.toLowerCase() === "dca" ? "dca" : "channel", n: Number(m[2]) });
      } else if (isObj(s) && typeof s.dca === "number") strips.push({ kind: "dca", n: s.dca });
      else if (isObj(s) && typeof s.channel === "number") strips.push({ kind: "channel", n: s.channel });
    }
    if (name && strips.length) out.push({ name, strips });
  }
  return out;
}

/** An input's source in words: "Stage box A · Mic 5", "Stage box A · input 3". */
function sourceText(src: Obj | undefined): string {
  if (!src) return "";
  const origin = obj(src.origin);
  const device = str(origin.device) || str(src.machine) || str(src.via);
  const ch = str(origin.channel) || (typeof src.via_channel === "number" ? `input ${src.via_channel}` : "");
  if (device && ch) return `${device} · ${ch}`;
  return device || str(src.label);
}

/**
 * The desk as the Console draws it, from the engine's state (null: none, the desk doesn't
 * run). `extraLayers`: custom layers Vesper keeps beside the desk (Config), if any.
 */
export function readDesk(desk: unknown, extraLayers?: unknown): DeskView | null {
  if (!isObj(desk)) return null;
  const s = obj(desk.settings);
  const strips = arr(desk.strips);
  const places = stripPlaces(strips);
  const preamp = arr(desk.preamp);
  const active = arr(desk.active);
  const inputSources = arr(desk.input_sources).map(obj);
  const sourceByInput = new Map<number, Obj>();
  for (const src of inputSources) sourceByInput.set(num(src.input, 0), src);
  const channelInput = new Map<number, number>();
  for (const st of strips) {
    const x = obj(st);
    if (x.kind === "channel" && typeof x.input === "number") channelInput.set(num(x.index, 0), x.input);
  }

  const channels: ChannelView[] = arr(s.channels).map((c, i) => {
    const o = obj(c);
    const n = i + 1;
    const fxSends = arr(o.fx_sends).map(sendOf);
    const pre = obj(preamp[i]);
    const input = channelInput.get(n) ?? (typeof o.source === "number" ? o.source : n);
    // The second of a pair: its first carries the link.
    const prev = i > 0 ? obj(arr(s.channels)[i - 1]) : {};
    const linked = bool(o.link) || (n % 2 === 0 && bool(prev.link));
    return {
      n,
      name: str(o.name) || `Ch ${n}`,
      color: str(o.color),
      fader: num(o.fader, 0),
      mute: bool(o.mute),
      pan: num(o.pan, 0),
      solo: bool(o.solo),
      linked,
      parked: active[i] === false || o.shown === false,
      phantom: bool(pre.phantom),
      gate: bool(obj(o.gate).on),
      dyn: bool(obj(o.comp).on) || bool(obj(o.limiter).on) || bool(obj(o.deesser).on),
      fx: fxSends.some((f) => f.on),
      iem: bool(o.iem),
      eq: eqOf(o),
      sends: arr(o.sends).map(sendOf),
      fxSends,
      stream: isObj(o.stream) ? sendOf(o.stream) : { on: true, level: 0 },
      muteGroups: arr(o.mute_groups).map(bool),
      source: sourceText(sourceByInput.get(input)),
      safe: bool(o.safe),
      automix: bool(o.automix),
      automixWeight: num(o.automix_weight, 0),
      follows: str(o.follows),
    };
  });

  // The desk's own counts (IDN's: `COUNTS`); a state listing fewer shows fewer.
  const list = (kind: BusKind, key: string) => arr(s[key]).map((b, i) => busOf(kind, i + 1, b, places));

  const dcaMembers = (k: number) => channels.filter((_, i) => bool(arr(obj(arr(s.channels)[i]).dca)[k - 1])).map((c) => c.n);
  const dcas: DcaView[] = arr(s.dca).map((d, i) => {
    const o = obj(d);
    return { index: i + 1, name: str(o.name) || `DCA ${i + 1}`, color: str(o.color), fader: num(o.fader, 0), mute: bool(o.mute), members: dcaMembers(i + 1) };
  });
  const muteGroups: MuteGroupView[] = arr(s.mute_groups).map((g, i) => {
    const o = obj(g);
    return { index: i + 1, name: str(o.name) || `Mute ${i + 1}`, on: bool(o.on) };
  });

  const snap = desk.snapshot;
  const snapshot = isObj(snap) && str(snap.name) ? { name: str(snap.name), changed: bool(snap.changed) } : typeof snap === "string" && snap ? { name: snap, changed: false } : null;

  const sources = [...new Set(inputSources.map((x) => str(obj(x.origin).device) || str(x.machine) || str(x.via)).filter((n) => n))];
  const iem = obj(desk.iem);
  const dsp = desk.dsp_load_pct;
  const anySolo = typeof desk.any_solo === "boolean" ? desk.any_solo : channels.some((c) => c.solo);

  return {
    channels,
    main: busOf("main", 1, s.main, places),
    stream: busOf("stream", 1, s.stream, places),
    headphones: busOf("headphones", 1, s.monitor, places),
    aux: list("aux", "aux"),
    groups: list("group", "groups"),
    matrix: list("matrix", "matrix"),
    fx: list("fx", "fx"),
    dcas,
    muteGroups,
    soloAfl: bool(s.solo_afl),
    anySolo,
    snapshot,
    snapshots: arr(desk.snapshots).filter((n): n is string => typeof n === "string" && !!n),
    layers: readLayers(extraLayers ?? desk.layers),
    sources,
    iem: { channels: arr(iem.channels).length, phones: arr(iem.phones).length },
    ...(typeof dsp === "number" && Number.isFinite(dsp) ? { dspPercent: dsp } : {}),
    talkback: bool(obj(s.talkback).on),
    automix: bool(s.automix),
    starters: readStarters(desk),
  };
}

/** What is heard in the headphones now: the soloed channels and the buses listened to, by name. */
export function soloNames(d: Pick<DeskView, "channels" | "aux" | "groups" | "matrix" | "fx" | "main" | "stream">): string[] {
  const out = d.channels.filter((c) => c.solo).map((c) => c.name);
  for (const b of [d.main, d.stream, ...d.aux, ...d.groups, ...d.matrix, ...d.fx]) if (b.listen) out.push(b.name);
  return out;
}

/** What a snapshot's recall leaves as it is (recall safes), by name: channels, then buses. */
export function safeNames(d: Pick<DeskView, "channels" | "main" | "stream" | "headphones" | "aux" | "groups" | "matrix" | "fx">): string[] {
  const out = d.channels.filter((c) => c.safe).map((c) => c.name);
  for (const b of [d.main, d.stream, d.headphones, ...d.aux, ...d.groups, ...d.matrix, ...d.fx]) if (b.safe) out.push(b.name);
  return out;
}

/** A fader's level is off. */
export const isOff = (db: number) => db <= OFF_DB;
