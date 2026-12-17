// One channel in full, for the rack above the faders and the channel window (CantorConsoleB):
// the engine's channel settings (IDN's idn-mixer `Channel`: trim, polarity, delay, the filters,
// gate, EQ, compressor, sends with their tap points, routing, recall safe) and its stage box
// preamp (`preamp[n]`, only where the stage box takes preamp control), read defensively; the
// commands that change them; and the graphs' geometry (EQ points, gate and compressor curves,
// the RTA). Pure (unit tested).

import type { CantorCommand } from "$protocol";
import type { EqBand } from "./desk";
import { channelCmd } from "./commands";
import { EQ_H, EQ_W } from "./eqCurve";
import { OFF_DB } from "./law";

/** What the gate does (IDN's `GateMode`). */
export type GateMode = "gate" | "expander" | "ducker";

export interface GateView {
  on: boolean;
  mode: GateMode;
  threshold: number;
  /** How far it closes, dB. */
  range: number;
  attack: number;
  hold: number;
  release: number;
  /** The expander's ratio (1–10). */
  ratio: number;
  /** The channel whose sound opens it (from 1); 0: its own. */
  key: number;
  /** The key's filters, Hz (0: off). */
  keyHpf: number;
  keyLpf: number;
}

export interface CompView {
  on: boolean;
  threshold: number;
  ratio: number;
  attack: number;
  release: number;
  knee: number;
  makeup: number;
  /** % of the compressed sound heard (under 100: parallel). */
  mix: number;
  detect: "peak" | "rms";
  autoRelease: boolean;
  /** The channel that drives it (from 1); 0: its own. */
  key: number;
  keyHpf: number;
}

/** Where on the strip a send is taken (IDN's `SendTap`, five places). */
export type SendTap = "input" | "pre_eq" | "post_eq" | "pre_fader" | "post_fader";

export const TAPS: { id: SendTap; label: string; tip: string }[] = [
  { id: "input", label: "Input", tip: "Input: as it came, before the trim and everything after" },
  { id: "pre_eq", label: "Pre EQ", tip: "Pre EQ: after the filters and gate, before the EQ" },
  { id: "post_eq", label: "Post EQ", tip: "Post EQ: after the EQ, before the compressor" },
  { id: "pre_fader", label: "Pre", tip: "Pre fader: after the processing, before the fader" },
  { id: "post_fader", label: "Post", tip: "Post fader: after the fader" },
];

export interface SendDetail {
  on: boolean;
  level: number;
  /** Where it is taken: its own tap, else as `pre` (or the bus) says. */
  tap: SendTap;
  /** −1 … +1; null: as the channel's pan. */
  pan: number | null;
}

/** A channel's stage box preamp (only where the stage box takes preamp control). */
export interface PreampView {
  gainDb: number;
  phantom: boolean;
  invert: boolean;
}

export interface ChannelDetail {
  n: number;
  name: string;
  color: string;
  /** The desk input it takes (from 1; 0: none). */
  source: number;
  /** The first of a stereo pair (it and the next). */
  link: boolean;
  /** The second of a pair: the first's settings play on it. */
  pairSecond: boolean;
  /** Recall safe: a snapshot's recall leaves it as it is. */
  safe: boolean;
  trim: number;
  polarity: boolean;
  delay: number;
  hpf: number;
  lpf: number;
  hpfLast: number;
  lpfLast: number;
  gate: GateView;
  eqOn: boolean;
  /** The engine's bands (eight; the window shows the first six). */
  eq: EqBand[];
  comp: CompView;
  /** To the aux buses (1–16). */
  sends: SendDetail[];
  stream: SendDetail;
  pan: number;
  main: boolean;
  groups: boolean[];
  dca: boolean[];
  muteGroups: boolean[];
  iem: boolean;
  preamp: PreampView | null;
  /** In the auto-mix, and its weight there (dB, −12 … +12). */
  automix: boolean;
  automixWeight: number;
  /** The camera it follows (audio follows video); "" : none. */
  follows: string;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const bool = (v: unknown): boolean => v === true;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The bands the channel window shows (the engine has eight; two stay unused). */
export const EQ_SHOWN = 6;

const TAP_IDS = new Set<string>(TAPS.map((t) => t.id));

function sendOf(v: unknown, busPre: boolean): SendDetail {
  const o = obj(v);
  const pre = typeof o.pre === "boolean" ? o.pre : busPre;
  const tap = typeof o.tap === "string" && TAP_IDS.has(o.tap) ? (o.tap as SendTap) : pre ? "pre_fader" : "post_fader";
  return { on: bool(o.on), level: num(o.level, 0), tap, pan: typeof o.pan === "number" ? o.pan : null };
}

/** The desk's settings object (its state's `settings`). */
const settingsOf = (desk: unknown) => obj(obj(desk).settings);

/** Channel `n` (from 1) in full, or null (no such channel, no desk). */
export function readChannel(desk: unknown, n: number): ChannelDetail | null {
  const s = settingsOf(desk);
  const list = arr(s.channels);
  if (!Number.isInteger(n) || n < 1 || n > list.length) return null;
  const o = obj(list[n - 1]);
  const prev = n > 1 ? obj(list[n - 2]) : {};
  const g = obj(o.gate);
  const c = obj(o.comp);
  const auxPre = arr(s.aux).map((b) => bool(obj(b).pre));
  const pre = obj(arr(obj(desk).preamp)[n - 1]);
  const mode = str(g.mode, "gate");
  return {
    n,
    name: str(o.name) || `Ch ${n}`,
    color: str(o.color),
    source: typeof o.source === "number" ? o.source : n,
    link: n % 2 === 1 && bool(o.link),
    pairSecond: n % 2 === 0 && bool(prev.link),
    safe: bool(o.safe),
    trim: num(o.trim, 0),
    polarity: bool(o.polarity),
    delay: num(o.delay, 0),
    hpf: num(o.hpf, 0),
    lpf: num(o.lpf, 0),
    hpfLast: num(o.hpf_last, 80),
    lpfLast: num(o.lpf_last, 12000),
    gate: {
      on: bool(g.on),
      mode: mode === "expander" || mode === "ducker" ? mode : "gate",
      threshold: num(g.threshold, -50),
      range: num(g.range, 40),
      attack: num(g.attack, 1),
      hold: num(g.hold, 50),
      release: num(g.release, 200),
      ratio: num(g.ratio, 2),
      key: num(g.key, 0),
      keyHpf: num(g.key_hpf, 0),
      keyLpf: num(g.key_lpf, 0),
    },
    eqOn: o.eq_on !== false,
    eq: arr(o.eq).map((b) => {
      const x = obj(b);
      return { on: x.on !== false, shape: str(x.shape, "peak"), freq: num(x.freq, 1000), gain: num(x.gain, 0), q: num(x.q, 0.707) };
    }),
    comp: {
      on: bool(c.on),
      threshold: num(c.threshold, -20),
      ratio: num(c.ratio, 3),
      attack: num(c.attack, 10),
      release: num(c.release, 100),
      knee: num(c.knee, 2),
      makeup: num(c.makeup, 0),
      mix: num(c.mix, 100),
      detect: c.detect === "rms" ? "rms" : "peak",
      autoRelease: bool(c.auto_release),
      key: num(c.key, 0),
      keyHpf: num(c.key_hpf, 0),
    },
    sends: arr(o.sends).map((v, i) => sendOf(v, auxPre[i] ?? false)),
    stream: sendOf(isObj(o.stream) ? o.stream : { on: true, level: 0 }, false),
    pan: num(o.pan, 0),
    main: o.main !== false,
    groups: arr(o.groups).map(bool),
    dca: arr(o.dca).map(bool),
    muteGroups: arr(o.mute_groups).map(bool),
    iem: bool(o.iem),
    automix: bool(o.automix),
    automixWeight: num(o.automix_weight, 0),
    follows: str(o.follows),
    preamp: isObj(arr(obj(desk).preamp)[n - 1]) ? { gainDb: num(pre.gain_db, 0), phantom: bool(pre.phantom), invert: bool(pre.invert) } : null,
  };
}

/** The channel presets' names the desk keeps (its state's `presets`). */
export function readPresets(desk: unknown): string[] {
  const d = obj(desk);
  const list = Array.isArray(d.presets) ? d.presets : arr(obj(d.settings).presets);
  return list.filter((p): p is string => typeof p === "string" && !!p);
}

/** The desk inputs a channel can take (the picker): 1 … `count`, each with its source in words. */
export function deskInputs(desk: unknown, count = 64): { input: number; text: string }[] {
  const by = new Map<number, string>();
  for (const src of arr(obj(desk).input_sources)) {
    const o = obj(src);
    const origin = obj(o.origin);
    const device = str(origin.device) || str(o.machine) || str(o.via);
    const ch = str(origin.channel);
    const text = device && ch ? `${device} · ${ch}` : device || str(o.label);
    if (typeof o.input === "number" && text) by.set(o.input, text);
  }
  const n = Math.max(count, ...by.keys());
  return Array.from({ length: n }, (_, i) => ({ input: i + 1, text: by.get(i + 1) ?? "" }));
}

/** An array patch setting element `i` (from 0) only: `[null, null, v]` (null keeps one). */
export function at(i: number, v: unknown): unknown[] {
  const out: unknown[] = Array.from({ length: i }, () => null);
  out.push(v);
  return out;
}

/** EQ band `i` (from 0) of channel `n` changed. */
export const eqBandCmd = (n: number, i: number, patch: Partial<EqBand>): CantorCommand => channelCmd(n, { eq: at(i, patch) });

/** Aux send `bus` (from 1) of channel `n` changed (level, on, tap, pan). */
export function auxSendCmd(n: number, bus: number, patch: { on?: boolean; level?: number; tap?: SendTap; pan?: number }): CantorCommand {
  return channelCmd(n, { sends: at(bus - 1, patch) });
}

/** Channel `n`'s send to the stream bus changed. */
export const streamSendCmd = (n: number, patch: { on?: boolean; level?: number; tap?: SendTap }): CantorCommand => channelCmd(n, { stream: patch });

/** A send's level from a fader: on above −∞, off at the bottom. */
export function sendLevel(db: number): { on: boolean; level: number } {
  return db > OFF_DB ? { on: true, level: db } : { on: false, level: OFF_DB };
}

/** The stage box preamp (operators; only where the stage box takes preamp control). */
export const preampCmd = (n: number, patch: { gain_db?: number; phantom?: boolean; invert?: boolean }): CantorCommand => ({ cmd: "preamp", body: { n, ...patch } });

/** Membership `i` (from 1) of a channel's groups, DCAs or mute groups. */
export const memberCmd = (n: number, what: "groups" | "dca" | "mute_groups", i: number, on: boolean): CantorCommand => channelCmd(n, { [what]: at(i - 1, on) });

export const presetSaveCmd = (name: string, n: number): CantorCommand => ({ cmd: "preset_save", body: { name, n } });
export const presetLoadCmd = (name: string, n: number): CantorCommand => ({ cmd: "preset_load", body: { name, n } });
export const presetDeleteCmd = (name: string): CantorCommand => ({ cmd: "preset_delete", body: { name } });
/** Channel `from`'s processing copied onto `n` (Paste). */
export const copyChannelCmd = (from: number, n: number): CantorCommand => ({ cmd: "copy_channel", body: { from, n } });
/** Channel `n` as on a fresh desk (its name, colour, inputs and link kept). */
export const resetChannelCmd = (n: number): CantorCommand => ({ cmd: "channel_reset", body: { n } });

/** A preset's name for channel `name`: the name, then "<name> 2", …, at most `max` characters. */
export function newPresetName(name: string, names: readonly string[], max = 64): string {
  const base = [...(name.trim() || "Preset")].slice(0, max).join("").trimEnd();
  if (!names.includes(base)) return base;
  for (let k = 2; ; k++) {
    const suffix = ` ${k}`;
    const c = `${[...base].slice(0, max - suffix.length).join("").trimEnd()}${suffix}`;
    if (!names.includes(c)) return c;
  }
}

// ---- Words ----

/** "80 Hz", "1.2 kHz", "12 kHz". */
export function freqText(f: number): string {
  if (f >= 10_000) return `${Math.round(f / 1000)} kHz`;
  if (f >= 1000) return `${(Math.round(f / 100) / 10).toFixed(1).replace(/\.0$/, "")} kHz`;
  return `${Math.round(f)} Hz`;
}

/** "+3.0 dB", "−4.5 dB", "0.0 dB" (a real minus sign). */
export function gainText(db: number): string {
  const r = Math.round(db * 10) / 10;
  const body = Math.abs(r).toFixed(1);
  return `${r > 0 ? "+" : r < 0 ? "−" : ""}${body} dB`;
}

/** A frequency rounded as the controls show it (2–3 significant figures). */
export function roundFreq(f: number): number {
  if (f >= 1000) return Math.round(f / 100) * 100;
  if (f >= 100) return Math.round(f / 5) * 5;
  return Math.round(f);
}

// ---- The EQ graph (the thumbnail's 600 × 200 box, `eqCurve.ts`) ----

const F_MIN = 20;
const F_MAX = 20_000;
/** dB per box unit, as `eqCurve.ts` draws (±15 dB fills ±93 of 200). */
const PER_DB = 6.2;

/** Across the graph (0–1) for a frequency, 20 Hz to 20 kHz on a log scale. */
export const xOfFreq = (f: number) => clamp(Math.log10(Math.max(f, F_MIN) / F_MIN) / 3, 0, 1);
/** The frequency at `x` (0–1) across. */
export const freqOfX = (x: number) => F_MIN * Math.pow(F_MAX / F_MIN, clamp(x, 0, 1));
/** Down the graph (0–1) for a gain, dB (0 dB in the middle). */
export const yOfGain = (db: number) => clamp(0.5 - (db * PER_DB) / EQ_H, 0, 1);
/** The gain at `y` (0–1) down, dB, within ±15. */
export const gainOfY = (y: number) => clamp(Math.round(((0.5 - y) * EQ_H) / PER_DB * 2) / 2, -15, 15);

/** The low cut's place: off reads at 20 Hz. */
export const LOW_CUT = { min: 20, max: 400 } as const;
export const HIGH_CUT = { min: 2000, max: 20_000 } as const;

/** A point on the EQ graph a band (or a cut) is dragged by. */
export interface EqPoint {
  id: string;
  /** The band (from 0), or −1 / −2 for the low and high cut. */
  band: number;
  x: number;
  y: number;
  on: boolean;
  color: string;
  label: string;
}

/** The six bands' colours, then the cuts'. */
export const BAND_COLORS = ["#f06a6a", "#f08a5d", "#4fc4be", "#7fb2ff", "#c792ea", "#7fd67f"];
export const CUT_COLORS = { low: "#e4d27a", high: "#9aa0ae" };

/** The points on the graph: the low cut, bands 1–6, the high cut. */
export function eqPoints(ch: Pick<ChannelDetail, "eq" | "eqOn" | "hpf" | "lpf" | "hpfLast" | "lpfLast">): EqPoint[] {
  const pts: EqPoint[] = [];
  pts.push({ id: "lc", band: -1, x: xOfFreq(ch.hpf > 0 ? ch.hpf : ch.hpfLast), y: 0.5, on: ch.hpf > 0, color: CUT_COLORS.low, label: `Low cut ${ch.hpf > 0 ? freqText(ch.hpf) : "off"}` });
  ch.eq.slice(0, EQ_SHOWN).forEach((b, i) => {
    pts.push({ id: `b${i + 1}`, band: i, x: xOfFreq(b.freq), y: yOfGain(b.gain), on: ch.eqOn && b.on, color: BAND_COLORS[i]!, label: `Band ${i + 1}${b.on ? "" : " (off)"}: ${gainText(b.gain)} at ${freqText(b.freq)}` });
  });
  pts.push({ id: "hc", band: -2, x: xOfFreq(ch.lpf > 0 ? ch.lpf : ch.lpfLast), y: 0.5, on: ch.lpf > 0, color: CUT_COLORS.high, label: `High cut ${ch.lpf > 0 ? freqText(ch.lpf) : "off"}` });
  return pts;
}

/** The command for a point dragged to (`x`, `y`) on the graph: a band's frequency and gain
 *  (a shelf or bell), a cut's frequency (within its range). */
export function dragCmd(n: number, p: Pick<EqPoint, "band">, x: number, y: number): CantorCommand {
  const f = roundFreq(freqOfX(x));
  if (p.band === -1) return channelCmd(n, { hpf: clamp(f, LOW_CUT.min, LOW_CUT.max) });
  if (p.band === -2) return channelCmd(n, { lpf: clamp(f, HIGH_CUT.min, HIGH_CUT.max) });
  return eqBandCmd(n, p.band, { freq: f, gain: gainOfY(y) });
}

/** A double-click on a point: a band or cut on or off. */
export function togglePointCmd(n: number, ch: Pick<ChannelDetail, "eq" | "hpf" | "lpf">, p: Pick<EqPoint, "band">): CantorCommand {
  if (p.band === -1) return channelCmd(n, { hpf_on: !(ch.hpf > 0) });
  if (p.band === -2) return channelCmd(n, { lpf_on: !(ch.lpf > 0) });
  return eqBandCmd(n, p.band, { on: !(ch.eq[p.band]?.on ?? true) });
}

/** The shapes the window offers for a band (the design's LShv / PEQ / HShv), plus the band's own
 *  when the desk holds another. */
export function bandShapes(shape: string): { id: string; label: string }[] {
  const base = [
    { id: "low_shelf", label: "LShv" },
    { id: "peak", label: "PEQ" },
    { id: "high_shelf", label: "HShv" },
  ];
  const other: Record<string, string> = { veq: "VEQ", notch: "Notch", high_pass: "HPF", low_pass: "LPF" };
  return base.some((b) => b.id === shape) ? base : [...base, { id: shape, label: other[shape] ?? shape }];
}

/** A band's control reset by a double-click: its defaults on a fresh desk (gain 0, Q 0.7, the
 *  frequency of its place). */
export const BAND_DEFAULT_FREQ = [100, 250, 1000, 2500, 6000, 10000];
export function bandResetCmd(n: number, i: number, what: "gain" | "freq" | "q"): CantorCommand {
  if (what === "gain") return eqBandCmd(n, i, { gain: 0 });
  if (what === "q") return eqBandCmd(n, i, { q: 0.707 });
  return eqBandCmd(n, i, { freq: BAND_DEFAULT_FREQ[i] ?? 1000 });
}

/** The RTA's bars (`rta`: 120 bands, 20 Hz–20 kHz, dBFS) as a path in the 600 × 200 box:
 *  −90 dBFS at the bottom, 0 at the top. */
export function rtaPath(bands: readonly (number | null)[]): string {
  if (!bands.length) return "";
  const w = EQ_W / bands.length;
  let d = "";
  bands.forEach((v, i) => {
    if (v === null || v <= -90) return;
    const h = Math.min(EQ_H, ((v + 90) / 90) * EQ_H);
    d += `M${(i * w).toFixed(1)} ${EQ_H} V${(EQ_H - h).toFixed(1)} h${Math.max(1, w - 1).toFixed(1)} V${EQ_H} Z`;
  });
  return d;
}

// ---- The dynamics graphs (a 100 × 100 box: input across, output up) ----

/** The gate's output for an input level (dB), by its mode. */
export function gateOut(g: Pick<GateView, "mode" | "threshold" | "range" | "ratio">, input: number): number {
  switch (g.mode) {
    case "ducker":
      return input > g.threshold ? input - g.range : input;
    case "expander":
      return input >= g.threshold ? input : Math.max(input - g.range, g.threshold + (input - g.threshold) * Math.max(1, g.ratio));
    default:
      return input >= g.threshold ? input : input - g.range;
  }
}

/** The gate's curve, −80 to 0 dB both ways. */
export function gatePath(g: Pick<GateView, "mode" | "threshold" | "range" | "ratio">): string {
  let d = "";
  for (let x = 0; x <= 100; x += 1) {
    const input = -80 + x * 0.8;
    const y = 100 - (clamp(gateOut(g, input), -80, 0) + 80) / 0.8;
    d += `${x ? " L" : "M"}${x} ${y.toFixed(1)}`;
  }
  return d;
}

/** The compressor's output for an input level (dB), with its soft knee. */
export function compOut(c: Pick<CompView, "threshold" | "ratio" | "knee">, input: number): number {
  const r = Math.max(1, c.ratio);
  const k = Math.max(0, c.knee);
  const over = input - c.threshold;
  if (2 * over < -k) return input;
  if (k > 0 && 2 * Math.abs(over) <= k) return input + ((1 / r - 1) * (over + k / 2) ** 2) / (2 * k);
  return c.threshold + over / r;
}

/** The compressor's curve, −60 to 0 dB both ways. */
export function compPath(c: Pick<CompView, "threshold" | "ratio" | "knee">): string {
  let d = "";
  for (let x = 0; x <= 100; x += 2) {
    const input = -60 + x * 0.6;
    const y = 100 - (clamp(compOut(c, input), -60, 0) + 60) / 0.6;
    d += `${x ? " L" : "M"}${x} ${y.toFixed(1)}`;
  }
  return d;
}

/** Where a threshold sits across a graph (0–100) spanning `floor` dB to 0. */
export const thresholdX = (db: number, floor: number) => clamp(((db - floor) / -floor) * 100, 0, 100);

// ---- The rack's sends ----

/** The six sends the rack shows: those that are on (the auxes in order, then the stream), then
 *  the first auxes that are off, so the same six stay put while nothing changes. */
export function rackSends(ch: Pick<ChannelDetail, "sends" | "stream">, names: readonly string[], count = 6): { key: string; bus: number | "stream"; name: string; code: string; send: SendDetail }[] {
  const all = [
    ...ch.sends.map((s, i) => ({ key: `aux${i + 1}`, bus: i + 1 as number | "stream", name: names[i] ?? `Aux ${i + 1}`, code: `A${i + 1}`, send: s })),
    { key: "stream", bus: "stream" as const, name: "Stream", code: "ST", send: ch.stream },
  ];
  const on = all.filter((x) => x.send.on);
  const off = all.filter((x) => !x.send.on && x.bus !== "stream");
  return [...on, ...off].slice(0, count);
}

/** A send's estimated level for its meter: the channel's level where it is taken (its input
 *  before the fader, its output after), plus the send's level. Keys as `meters.ts` reads them,
 *  with the offset: `ch:3+-6`. */
export function sendMeterKey(n: number, s: Pick<SendDetail, "on" | "level" | "tap">): string | null {
  if (!s.on || s.level <= OFF_DB) return null;
  const base = s.tap === "post_fader" ? `ch:${n}` : `chin:${n}`;
  return `${base}+${Math.round(s.level * 10) / 10}`;
}

/** How the rack and the channel window change the desk (the Console's queue): `send` queues a
 *  control's latest change (shown as `value` until the desk has it), `run` sends at once and
 *  waits (presets, copy, reset), `shown` / `shownOn` read a control as shown. */
export interface Ctl {
  send(key: string, cmd: CantorCommand, value?: number): void;
  run(what: string, cmds: CantorCommand[]): Promise<boolean>;
  shown(key: string, desk: number): number;
  shownOn(key: string, desk: boolean): boolean;
  /** Admin actions allowed (routing, link, recall safes). */
  admin: boolean;
}

/** A channel's controls through `ctl`, keyed `ch:N:<what>` (the rack and the window share them,
 *  so a change on its way shows in both). */
export function chControls(ctl: Ctl, n: number) {
  const key = (what: string) => `ch:${n}:${what}`;
  return {
    /** A number as shown. */
    num: (what: string, desk: number) => ctl.shown(key(what), desk),
    /** A switch as shown. */
    on: (what: string, desk: boolean) => ctl.shownOn(key(what), desk),
    /** Sets a number. */
    set: (what: string, cmd: CantorCommand, v: number) => ctl.send(key(what), cmd, v),
    /** Sets a channel setting (a merge patch) shown as `v`. */
    patch: (what: string, patch: Record<string, unknown>, v: number) => ctl.send(key(what), channelCmd(n, patch), v),
    /** Flips a switch: `make` builds the command for its new state. */
    flip: (what: string, desk: boolean, make: (on: boolean) => CantorCommand) => {
      const v = !ctl.shownOn(key(what), desk);
      ctl.send(key(what), make(v), v ? 1 : 0);
    },
  };
}
