// The effects (the plan's "FX"): the 8 FX buses' effects (IDN's idn-mixer built-ins: a reverb, a
// stereo delay with ping-pong, a chorus; or a CLAP/VST3 plugin chain on the bus; or off), a
// channel's sends to them with their tap points, an FX return's sends into the aux buses (a
// reverb in the wedges), and a channel's inserts (noise suppression,
// de-esser, limiter, then its plugin chain), read defensively from the engine's state; the
// commands that change them; tap tempo; the plugin list and a plugin's parameters as the server
// answers them. Pure (unit tested).

import type { CantorCommand } from "$protocol";
import { busDefaultName } from "./desk";
import { busCmd, channelCmd } from "./commands";
import { type SendDetail, type SendTap, TAPS, at } from "./channel";
import { MATRIX_ORDER } from "./bus";
import { OFF_DB } from "./law";

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const bool = (v: unknown): boolean => v === true;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** An FX bus's built-in effect (IDN's `EffectKind`). */
export type EffectKind = "none" | "reverb" | "delay" | "chorus";
/** What an FX bus does: a built-in, a plugin chain, or nothing. */
export type FxMode = "off" | "reverb" | "delay" | "chorus" | "plugin";

/** IDN's `fx::Effect`: each kind reads its own fields. */
export interface EffectView {
  kind: EffectKind;
  /** Reverb: the room's size, 0–1 (how long it rings). */
  size: number;
  /** Reverb: how fast the highs die away, 0–1. */
  damping: number;
  /** Reverb: before the first reflection, ms (0–200). */
  predelay: number;
  /** Reverb: stereo width, 0–1. */
  width: number;
  /** Delay: ms (1–2000). */
  time: number;
  /** Delay: how much comes round again, 0–0.95. */
  feedback: number;
  /** Delay: the repeats' low-pass, Hz (1000–20 000). */
  tone: number;
  /** Delay: repeats alternate left and right. */
  pingpong: boolean;
  /** Chorus: the sweep's rate, Hz (0.05–5). */
  rate: number;
  /** Chorus: the sweep's depth, ms (0.1–10). */
  depth: number;
}

/** One plugin in a strip's chain (IDN's `Insert`). */
export interface InsertView {
  /** As the plugin list gives it (`clap:PATH#ID`, `vst3:PATH#CLASS`). */
  key: string;
  name: string;
  /** Kept loaded, the sound passing round it. */
  bypass: boolean;
  /** `CLAP` or `VST3`, from its key. */
  format: string;
}

export interface FxBusView {
  /** From 1. */
  index: number;
  name: string;
  color: string;
  fader: number;
  mute: boolean;
  effect: EffectView;
  inserts: InsertView[];
  mode: FxMode;
  /** Its return goes into the main mix (the engine's `to_main`; on unless set off). */
  toMain: boolean;
  /** Its return's sends into aux 1–16 (the engine's `aux_sends`, after the return's fader). */
  auxSends: AuxSend[];
}

/** An FX return's send into an aux bus (a reverb in a wedge or an in-ear mix). */
export interface AuxSend {
  on: boolean;
  /** dB. */
  level: number;
}

/** The aux buses an FX return can be sent into (the engine's 16). */
export const AUX_SENDS = 16;

/** Where an FX return is heard besides its sends into the aux buses (`FxBusView.auxSends`): the
 *  main mix unless kept out of it (`to_main` false), and the matrix mixes that take it
 *  (whatever `to_main`: they take the return after its fader). */
export interface FxReturnTo {
  main: boolean;
  /** The matrix mixes (from 1) taking this return, on. */
  matrices: number[];
}

/** A plugin on the server (`GET /cantor/plugins`). */
export interface PluginInfo {
  key: string;
  name: string;
  vendor: string;
  format: string;
}

/** A plugin's parameter (`GET /cantor/plugin-params`). */
export interface PluginParam {
  id: number;
  name: string;
  min: number;
  max: number;
  default: number;
  value: number;
  /** Its value in the plugin's own words ("-6.0 dB"), when it says. */
  text: string;
}

/** A strip with a plugin chain: a channel (a pair's on its first) or an FX bus. */
export type PluginStrip = { channel: number } | { fx: number };

// ---- The effects' controls ----

/** What a control shows a field as. */
export interface EffectParam {
  field: Exclude<keyof EffectView, "kind" | "pingpong">;
  label: string;
  min: number;
  max: number;
  step: number;
  log?: boolean;
  /** The value shown in words. */
  format: (v: number) => string;
  /** A double-click's value. */
  reset: number;
}

const pct = (v: number) => `${Math.round(v * 100)} %`;
const msText = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${Math.round(v)} ms`);
const hz = (v: number) => (v >= 1000 ? `${(Math.round(v / 100) / 10).toFixed(1).replace(/\.0$/, "")} kHz` : `${Math.round(v * 100) / 100} Hz`);

/** Each built-in's controls, in the engine's ranges (IDN `fx::Effect`'s doc comments). */
export const EFFECT_PARAMS: Record<Exclude<EffectKind, "none">, EffectParam[]> = {
  reverb: [
    { field: "size", label: "Size (decay)", min: 0, max: 1, step: 0.01, format: pct, reset: 0.5 },
    { field: "predelay", label: "Pre-delay", min: 0, max: 200, step: 1, format: msText, reset: 20 },
    { field: "damping", label: "Damping (highs die)", min: 0, max: 1, step: 0.01, format: pct, reset: 0.5 },
    { field: "width", label: "Width", min: 0, max: 1, step: 0.01, format: pct, reset: 1 },
  ],
  delay: [
    { field: "time", label: "Time", min: 1, max: 2000, step: 1, log: true, format: msText, reset: 375 },
    { field: "feedback", label: "Feedback", min: 0, max: 0.95, step: 0.01, format: pct, reset: 0.35 },
    { field: "tone", label: "Tone (repeats' high cut)", min: 1000, max: 20000, step: 1, log: true, format: hz, reset: 8000 },
  ],
  chorus: [
    { field: "rate", label: "Rate", min: 0.05, max: 5, step: 0.01, log: true, format: hz, reset: 0.8 },
    { field: "depth", label: "Depth", min: 0.1, max: 10, step: 0.1, log: true, format: (v) => `${Math.round(v * 10) / 10} ms`, reset: 3 },
  ],
};

/** The kinds an FX bus offers, in order (Plugin only where the server lists any, or the bus has one). */
export function fxModes(pluginsListed: boolean, mode: FxMode): { id: FxMode; label: string }[] {
  const out: { id: FxMode; label: string }[] = [
    { id: "off", label: "Off" },
    { id: "reverb", label: "Reverb" },
    { id: "delay", label: "Delay" },
    { id: "chorus", label: "Chorus" },
  ];
  if (pluginsListed || mode === "plugin") out.push({ id: "plugin", label: "Plugin" });
  return out;
}

/** The words for a mode on a strip ("Reverb", "Plugin", "Off"). */
export const modeLabel = (m: FxMode) => (m === "off" ? "Off" : m === "plugin" ? "Plugin" : m[0]!.toUpperCase() + m.slice(1));

// ---- Reading ----

const KINDS = new Set<string>(["none", "reverb", "delay", "chorus"]);

/** An FX bus's effect; a missing field reads as the control's reset value. */
export function readEffect(v: unknown): EffectView {
  const o = obj(v);
  const kind = str(o.kind, "none");
  return {
    kind: KINDS.has(kind) ? (kind as EffectKind) : "none",
    size: num(o.size, 0.5),
    damping: num(o.damping, 0.5),
    predelay: num(o.predelay, 20),
    width: num(o.width, 1),
    time: num(o.time, 375),
    feedback: num(o.feedback, 0.35),
    tone: num(o.tone, 8000),
    pingpong: bool(o.pingpong),
    rate: num(o.rate, 0.8),
    depth: num(o.depth, 3),
  };
}

/** A plugin's format from its key (`clap:…` → CLAP, `vst3:…` → VST3). */
export function formatOf(key: string): string {
  const p = key.split(":")[0]?.toLowerCase() ?? "";
  return p === "clap" ? "CLAP" : p === "vst3" ? "VST3" : p.toUpperCase();
}

/** A plugin's name from its key when it has none: its file's (`clap:/p/Tidy.clap#id` → Tidy). */
export function nameOfKey(key: string): string {
  const path = key.replace(/^[a-z0-9]+:/i, "").split("#")[0] ?? "";
  return path.split(/[/\\]/).pop()?.replace(/\.(clap|vst3)$/i, "") || key;
}

/** A strip's plugin chain. */
export function readInserts(v: unknown): InsertView[] {
  return arr(v)
    .map(obj)
    .filter((o) => str(o.key) !== "")
    .map((o) => {
      const key = str(o.key);
      return { key, name: str(o.name) || nameOfKey(key), bypass: bool(o.bypass), format: formatOf(key) };
    });
}

/** What an FX bus does: its built-in, else its plugin chain, else nothing. */
export function fxMode(effect: Pick<EffectView, "kind">, inserts: readonly unknown[]): FxMode {
  if (effect.kind !== "none") return effect.kind;
  return inserts.length ? "plugin" : "off";
}

/** FX bus `k` (from 1) in full, or null (no such bus, no desk). */
export function readFxBus(desk: unknown, k: number): FxBusView | null {
  const raw = arr(obj(obj(desk).settings).fx)[k - 1];
  if (!isObj(raw)) return null;
  const effect = readEffect(raw.effect);
  const inserts = readInserts(raw.inserts);
  return {
    index: k,
    name: str(raw.name) || busDefaultName("fx", k),
    color: str(raw.color),
    fader: num(raw.fader, 0),
    mute: bool(raw.mute),
    effect,
    inserts,
    mode: fxMode(effect, inserts),
    toMain: raw.to_main !== false,
    auxSends: readAuxSends(raw.aux_sends),
  };
}

/** An FX return's sends into the aux buses: 16, one the desk holds nothing for off at −∞. */
export function readAuxSends(v: unknown): AuxSend[] {
  const list = arr(v);
  return Array.from({ length: AUX_SENDS }, (_, i) => {
    const o = obj(list[i]);
    return { on: bool(o.on), level: num(o.level, OFF_DB) };
  });
}

/** Every FX bus. */
export function readFxBuses(desk: unknown): FxBusView[] {
  const n = arr(obj(obj(desk).settings).fx).length;
  const out: FxBusView[] = [];
  for (let k = 1; k <= n; k++) {
    const b = readFxBus(desk, k);
    if (b) out.push(b);
  }
  return out;
}

/** Where FX return `k` is heard: main (`to_main`) and the matrix mixes taking it (in the matrix
 *  sources' order, `MATRIX_ORDER`, or as their `source_names` name them). */
export function fxReturnTo(desk: unknown, k: number): FxReturnTo {
  const matrices: number[] = [];
  arr(obj(obj(desk).settings).matrix).forEach((m, i) => {
    const o = obj(m);
    const names = arr(o.source_names).map((x) => str(x).trim().toLowerCase());
    const sources = arr(o.sources);
    const byName = names.indexOf(`fx ${k}`);
    const place = byName >= 0 ? byName : MATRIX_ORDER.findIndex((x) => x.kind === "fx" && x.index === k);
    const s = obj(sources[place]);
    if (bool(s.on) && num(s.level, 0) > OFF_DB) matrices.push(i + 1);
  });
  return { main: obj(arr(obj(obj(desk).settings).fx)[k - 1]).to_main !== false, matrices };
}

/** A plugin list as the server answers it (a list, or `{plugins: [...]}`). */
export function readPlugins(v: unknown): PluginInfo[] {
  const list = Array.isArray(v) ? v : arr(obj(v).plugins);
  return list
    .map(obj)
    .filter((o) => str(o.key) !== "")
    .map((o) => {
      const key = str(o.key);
      return { key, name: str(o.name) || key, vendor: str(o.vendor), format: str(o.format) || formatOf(key) };
    });
}

/** A plugin's parameters as the server answers them (a list, or `{params: [...]}`). */
export function readParams(v: unknown): PluginParam[] {
  const list = Array.isArray(v) ? v : arr(obj(v).params ?? obj(v).parameters);
  return list
    .map(obj)
    .filter((o) => typeof o.id === "number")
    .map((o) => {
      const min = num(o.min, 0);
      const max = Math.max(min, num(o.max, 1));
      return { id: o.id as number, name: str(o.name) || `Parameter ${o.id as number}`, min, max, default: clamp(num(o.default, min), min, max), value: clamp(num(o.value, min), min, max), text: str(o.text) };
    });
}

// ---- A channel's effects ----

export interface DeEsserView {
  on: boolean;
  /** Hz. */
  freq: number;
  /** dBFS, of the band above `freq`. */
  threshold: number;
  /** dB, the most it turns down. */
  range: number;
  /** Only the band above `freq` (split-band), or the whole signal. */
  split: boolean;
}

export interface LimiterView {
  on: boolean;
  /** dBFS. */
  ceiling: number;
  /** ms. */
  release: number;
}

export interface ChannelFx {
  n: number;
  /** To FX 1–8, in order. */
  sends: SendDetail[];
  /** Noise suppression. */
  denoise: boolean;
  /** % of the suppressed sound heard (0–100). */
  denoiseAmount: number;
  deesser: DeEsserView;
  limiter: LimiterView;
  inserts: InsertView[];
  /** The plugins after the processing (`post`, the usual) or before it, after the trim (`pre`). */
  insertPoint: "post" | "pre";
  /** The second of a stereo pair: its first's plugins and settings play on it. */
  pairSecond: boolean;
  /** The channel its plugins are on (a pair's: its first). */
  pluginChannel: number;
}

const TAP_IDS = new Set<string>(TAPS.map((t) => t.id));

/** An FX send (after the fader unless set otherwise, IDN). */
function fxSendOf(v: unknown): SendDetail {
  const o = obj(v);
  const tap = typeof o.tap === "string" && TAP_IDS.has(o.tap) ? (o.tap as SendTap) : o.pre === true ? "pre_fader" : "post_fader";
  return { on: bool(o.on), level: num(o.level, 0), tap, pan: typeof o.pan === "number" ? o.pan : null };
}

/** Channel `n`'s (from 1) effects, or null. */
export function readChannelFx(desk: unknown, n: number, count = 8): ChannelFx | null {
  const list = arr(obj(obj(desk).settings).channels);
  if (!Number.isInteger(n) || n < 1 || n > list.length) return null;
  const o = obj(list[n - 1]);
  const prev = n > 1 ? obj(list[n - 2]) : {};
  const pairSecond = n % 2 === 0 && bool(prev.link);
  const sends = arr(o.fx_sends).map(fxSendOf);
  while (sends.length < count) sends.push({ on: false, level: 0, tap: "post_fader", pan: null });
  const d = obj(o.deesser);
  const l = obj(o.limiter);
  return {
    n,
    sends,
    denoise: bool(o.denoise),
    denoiseAmount: num(o.denoise_amount, 100),
    deesser: { on: bool(d.on), freq: num(d.freq, 6000), threshold: num(d.threshold, -30), range: num(d.range, 6), split: d.split !== false },
    limiter: { on: bool(l.on), ceiling: num(l.ceiling, -1), release: num(l.release, 50) },
    inserts: readInserts(pairSecond ? prev.inserts : o.inserts),
    insertPoint: o.insert_point === "pre" ? "pre" : "post",
    pairSecond,
    pluginChannel: pairSecond ? n - 1 : n,
  };
}

/** The FX buses a channel's FX tab lists: those that are not off. */
export const activeFx = <T extends Pick<FxBusView, "mode">>(buses: readonly T[]) => buses.filter((b) => b.mode !== "off");

// ---- Commands ----

/** FX bus `k`'s effect changed (a merge patch of its fields). */
export const effectCmd = (k: number, patch: Partial<EffectView>): CantorCommand => busCmd("fx", k, { effect: patch });

/** The commands that make FX bus `k` do `mode`: a built-in's kind; Plugin and Off the effect
 *  none (Off also takes its plugins away, last first, so nothing runs on it). */
export function modeCmds(k: number, mode: FxMode, inserts: readonly unknown[]): CantorCommand[] {
  if (mode === "reverb" || mode === "delay" || mode === "chorus") return [effectCmd(k, { kind: mode })];
  const out = [effectCmd(k, { kind: "none" })];
  if (mode === "off") for (let i = inserts.length - 1; i >= 0; i--) out.push(insertCmd({ fx: k }, { op: "remove", index: i }));
  return out;
}

/** FX return `k` into the main mix or kept out of it (`fx {fx, to_main}`). */
export const toMainCmd = (k: number, on: boolean): CantorCommand => busCmd("fx", k, { to_main: on });

/** FX return `k`'s send into aux `a` (both from 1) changed (on, level). */
export const auxSendCmd = (k: number, a: number, patch: { on?: boolean; level?: number }): CantorCommand => busCmd("fx", k, { aux_sends: at(a - 1, patch) });

/** An untouched send's level on the desk (the engine's default: off at 0 dB). */
export const AUX_SEND_DEFAULT_DB = 0;

/** The level an FX return's send comes up at when switched on from −∞ or from the desk's
 *  untouched default, dB: heard, not at unity (a reverb in an in-ear mix at 0 dB is loud). */
export const AUX_SEND_START_DB = -10;

/** The patch that switches an FX return's send into an aux on or off: switched on while off at
 *  −∞ or at the desk's untouched default (0 dB), it comes up at −10 dB. A send someone set to
 *  0 dB on purpose, switched off and on again, comes up at −10 dB too (the desk can't tell the
 *  two apart): accepted, the slider is right there. */
export const auxSendFlip = (send: AuxSend | undefined, on: boolean): { on: boolean; level?: number } =>
  on && (!send || (!send.on && (send.level <= OFF_DB || send.level === AUX_SEND_DEFAULT_DB))) ? { on, level: AUX_SEND_START_DB } : { on };

/** The lowest level an FX return's send slider shows above −∞, dB (its bottom is off, −∞). */
export const AUX_SEND_FLOOR = -60;

/** A send slider's value as the engine takes it: its bottom (`AUX_SEND_FLOOR`) is −∞. */
export const auxSendLevel = (v: number) => (v <= AUX_SEND_FLOOR ? OFF_DB : Math.min(10, Math.round(v * 2) / 2));

/** The aux buses an FX return's rack lists, each as the desk names it, wedges (Config's) marked. */
export interface AuxTarget {
  /** From 1. */
  index: number;
  name: string;
  wedge: boolean;
}

export function auxTargets(names: readonly string[], wedges: readonly number[]): AuxTarget[] {
  return Array.from({ length: AUX_SENDS }, (_, i) => ({ index: i + 1, name: names[i] || busDefaultName("aux", i + 1), wedge: wedges.includes(i + 1) }));
}

/** Channel `n`'s send to FX `k` (from 1) changed (on, level, tap). */
export const fxSendCmd = (n: number, k: number, patch: { on?: boolean; level?: number; tap?: SendTap }): CantorCommand => channelCmd(n, { fx_sends: at(k - 1, patch) });

/** A change to a strip's plugin chain (IDN's `insert`). */
export type InsertOp = { op: "add"; key: string; name?: string } | { op: "remove"; index: number } | { op: "move"; index: number; to: number } | { op: "bypass"; index: number; on: boolean };

export const insertCmd = (strip: PluginStrip, op: InsertOp): CantorCommand => ({ cmd: "insert", body: { ...strip, ...op } });

/** A plugin's parameter set (in the parameter's range). */
export const pluginSetCmd = (strip: PluginStrip, index: number, param: number, value: number): CantorCommand => ({ cmd: "plugin_set", body: { ...strip, index, param, value } });

/** A plugin dragged from place `from` and dropped on place `to` (null: no move). */
export function moveOp(from: number, to: number, count: number): InsertOp | null {
  if (from === to || from < 0 || to < 0 || from >= count || to >= count) return null;
  return { op: "move", index: from, to };
}

/** The query for a plugin's parameters (`GET /cantor/plugin-params?…`). */
export function paramsQuery(strip: PluginStrip, index: number): string {
  return "channel" in strip ? `channel=${strip.channel}&index=${index}` : `fx=${strip.fx}&index=${index}`;
}

// ---- Tap tempo ----

/** Taps further apart than this start again, ms. */
export const TAP_GAP_MS = 2000;

/** The delay time from taps (their times, ms, oldest first): the mean of the last (up to four)
 *  intervals since the last gap, within the delay's 1–2000 ms; null with fewer than two. */
export function tapTempo(taps: readonly number[]): number | null {
  let start = 0;
  for (let i = 1; i < taps.length; i++) if (taps[i]! - taps[i - 1]! > TAP_GAP_MS || taps[i]! <= taps[i - 1]!) start = i;
  const run = taps.slice(start).slice(-5);
  if (run.length < 2) return null;
  const mean = (run[run.length - 1]! - run[0]!) / (run.length - 1);
  return clamp(Math.round(mean), 1, 2000);
}

/** The taps kept for the next: those since the last gap, at most five, with `now` added. */
export function addTap(taps: readonly number[], now: number): number[] {
  const last = taps[taps.length - 1];
  const kept = last !== undefined && now - last <= TAP_GAP_MS && now > last ? [...taps] : [];
  kept.push(now);
  return kept.slice(-5);
}

/** A delay time as a tempo ("120 BPM" for 500 ms). */
export const bpmText = (ms: number) => `${Math.round(60000 / Math.max(1, ms))} BPM`;

// ---- Plugins on an FX bus ----

/** A plugin parameter that sets its dry/wet balance (`Mix`, `Dry/Wet`, `Wet`, `Dry`). */
export const isMixParam = (name: string) => /\b(mix|wet|dry|blend)\b/i.test(name);

/** The hint beside a plugin's dry/wet control on an FX bus: the return must be all effect (the
 *  desk doesn't set it; the built-in effects are all wet). */
export const WET_HINT = "On an FX bus set this fully wet: the dry sound is already in the mix, the return is only the effect.";

// ---- Plugins running late ----

/** A strip's blocks passed on dry just now because its plugins didn't finish in time (the
 *  meters' late counts while they grow; 0: no warning). On an FX bus a late block passes the
 *  plain sends for that block. */
export const lateText = (late: number, fxBus = false) =>
  late > 0
    ? `${Math.round(late)} late block${Math.round(late) === 1 ? "" : "s"} just now: the plugins don't finish in time, so ${fxBus ? "the plain sends pass (no effect) for those blocks" : "the sound passes dry then"}`
    : "";
