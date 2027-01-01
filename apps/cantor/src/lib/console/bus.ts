// One bus in full, for the bus editor (opened from a bus strip's EQ): the engine's bus settings
// (IDN's idn-mixer `Bus`: name, colour, fader, mute, listen, recall safe, the 8-band EQ, the
// compressor and limiter, the 31-band graphic EQ on the main, aux, matrix and headphone buses,
// a matrix mix's sources, whether its loudness is metered) read defensively; the commands that change them; and the graphic
// EQ's and the matrix contents' geometry and words. Pure (unit tested).

import { type FeedbackMode, feedbackMode } from "./live";
import type { CantorCommand } from "$protocol";
import type { BusKind, EqBand } from "./desk";
import { COUNTS, busDefaultName } from "./desk";
import { busCmd } from "./commands";
import { type NoiseView, readNoise } from "./noise";
import { type CompView, type EqPoint, at, eqPoints, freqOfX, gainOfY, roundFreq } from "./channel";
import { EQ_H, EQ_W, responseDb } from "./eqCurve";
import { OFF_DB } from "./law";

/** The graphic EQ's bands, Hz (third-octave, IDN's `GEQ_BANDS`). */
export const GEQ_BANDS = [
  20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500,
  16000, 20000,
] as const;
/** A band's most boost or cut, dB. */
export const GEQ_RANGE = 15;
/** A third of an octave wide (the engine's bells). */
const GEQ_Q = 4.32;

/** The buses with a graphic EQ: main, aux, matrix and the headphones. */
export const hasGeq = (kind: BusKind) => kind === "main" || kind === "aux" || kind === "matrix" || kind === "headphones";

export interface LimiterView {
  on: boolean;
  /** dBFS. */
  ceiling: number;
  /** ms. */
  release: number;
}

export interface GeqView {
  on: boolean;
  /** Each band's gain, dB (31). */
  gains: number[];
}

/** A matrix mix's source: the main bus, an aux, a group or an FX return. */
export interface MatrixSource {
  /** Its place in the matrix's `sources` (from 0). */
  i: number;
  kind: "main" | "aux" | "group" | "fx";
  /** From 1 within its kind (1 for main). */
  index: number;
  on: boolean;
  /** dB. */
  level: number;
}

export interface BusDetail {
  kind: BusKind;
  index: number;
  name: string;
  color: string;
  fader: number;
  mute: boolean;
  /** Heard on the headphones while on. */
  listen: boolean;
  safe: boolean;
  /** Aux buses: sends taken before the channel faders. */
  pre: boolean;
  /** Aux buses: stereo. */
  stereo: boolean;
  eqOn: boolean;
  eq: EqBand[];
  comp: CompView;
  limiter: LimiterView;
  /** null: this bus has none (groups, FX, the stream). */
  geq: GeqView | null;
  /** A matrix mix's sources (others: empty). */
  sources: MatrixSource[];
  /** Its loudness is metered (LUFS): main and the stream bus always, another bus with its
   *  `loudness` on. */
  loudness: boolean;
  /** What the desk does about feedback on it (`off`, `detect`, `notch`). */
  feedback: FeedbackMode;
  noise: NoiseView;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const bool = (v: unknown): boolean => v === true;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** A matrix's sources in the engine's order: the main bus, each aux, each group, each FX return. */
export const MATRIX_ORDER: { kind: MatrixSource["kind"]; index: number }[] = [
  { kind: "main", index: 1 },
  ...Array.from({ length: COUNTS.aux }, (_, k) => ({ kind: "aux" as const, index: k + 1 })),
  ...Array.from({ length: COUNTS.group }, (_, k) => ({ kind: "group" as const, index: k + 1 })),
  ...Array.from({ length: COUNTS.fx }, (_, k) => ({ kind: "fx" as const, index: k + 1 })),
];

/** A saved source name (`main`, `aux 3`, `group 2`, `fx 1`) as a source, or null. */
export function sourceOfName(name: string): { kind: MatrixSource["kind"]; index: number } | null {
  const m = /^(main|aux|group|fx)\s*(\d*)$/i.exec(name.trim());
  if (!m) return null;
  const kind = m[1]!.toLowerCase() as MatrixSource["kind"];
  if (kind === "main") return { kind, index: 1 };
  const index = Number(m[2]);
  return Number.isInteger(index) && index > 0 ? { kind, index } : null;
}

/** A matrix's sources: in the engine's order (or as its `source_names` name them), every
 *  source listed, one the desk holds nothing for reading as off at 0 dB. */
export function readSources(o: Obj): MatrixSource[] {
  const list = arr(o.sources);
  const names = arr(o.source_names).map((n) => str(n));
  const len = Math.max(list.length, MATRIX_ORDER.length);
  const out: MatrixSource[] = [];
  for (let i = 0; i < len; i++) {
    const place = (names[i] ? sourceOfName(names[i]!) : null) ?? MATRIX_ORDER[i];
    if (!place) continue;
    const s = obj(list[i]);
    out.push({ i, kind: place.kind, index: place.index, on: bool(s.on), level: num(s.level, 0) });
  }
  return out;
}

/** The settings of bus `index` of `kind` in the desk's settings. */
function busSettings(s: Obj, kind: BusKind, index: number): unknown {
  switch (kind) {
    case "main":
      return s.main;
    case "stream":
      return s.stream;
    case "headphones":
      return s.monitor;
    case "aux":
      return arr(s.aux)[index - 1];
    case "group":
      return arr(s.groups)[index - 1];
    case "matrix":
      return arr(s.matrix)[index - 1];
    case "fx":
      return arr(s.fx)[index - 1];
  }
}

/** Bus `index` of `kind` in full, or null (no such bus, no desk). */
export function readBus(desk: unknown, kind: BusKind, index: number): BusDetail | null {
  const s = obj(obj(desk).settings);
  const raw = busSettings(s, kind, index);
  if (!isObj(raw)) return null;
  const o = raw;
  const c = obj(o.comp);
  const l = obj(o.limiter);
  const g = obj(o.geq);
  const gains = arr(g.gains);
  return {
    kind,
    index,
    name: str(o.name) || busDefaultName(kind, index),
    color: str(o.color),
    fader: num(o.fader, 0),
    mute: bool(o.mute),
    listen: bool(o.listen),
    safe: bool(o.safe),
    pre: bool(o.pre),
    stereo: bool(o.stereo),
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
      release: num(c.release, 150),
      knee: num(c.knee, 6),
      makeup: num(c.makeup, 0),
      mix: num(c.mix, 100),
      detect: c.detect === "rms" ? "rms" : "peak",
      autoRelease: bool(c.auto_release),
      key: num(c.key, 0),
      keyHpf: num(c.key_hpf, 0),
    },
    limiter: { on: bool(l.on), ceiling: num(l.ceiling, -1), release: num(l.release, 50) },
    geq: hasGeq(kind) ? { on: bool(g.on), gains: GEQ_BANDS.map((_, k) => clamp(num(gains[k], 0), -GEQ_RANGE, GEQ_RANGE)) } : null,
    sources: kind === "matrix" ? readSources(o) : [],
    loudness: alwaysMetered(kind) || o.loudness === true,
    feedback: feedbackMode(o.feedback, kind),
    noise: readNoise(desk, { kind, index }, o),
  };
}

// ---- Loudness ----

/** The buses whose loudness the desk always meters: main and the stream bus. */
export const alwaysMetered = (kind: BusKind) => kind === "main" || kind === "stream";

/** The buses with a Loudness switch (off by default: each metered bus costs a little CPU): the
 *  auxes, groups, matrix mixes, FX returns and the headphones; main and the stream bus are
 *  always metered (the server refuses `loudness` on them). */
export const canMeter = (kind: BusKind) => kind === "aux" || kind === "group" || kind === "matrix" || kind === "fx" || kind === "headphones";

/** A bus's loudness metered or not (`loudness` on its command). */
export const loudnessCmd = (kind: BusKind, index: number, on: boolean): CantorCommand => busCmd(kind, index, { loudness: on });

/** Every integrated loudness reading starts again (main, the stream bus and every metered bus:
 *  the engine's `loudness_reset` has no bus of its own). */
export const loudnessResetCmd = (): CantorCommand => ({ cmd: "loudness_reset", body: {} });

/** A LUFS reading in words ("−23.4", "—" before anything was measured). */
export const lufsText = (v: number) => (Number.isFinite(v) && v > -99 ? `${v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}` : "—");

/** Every bus the editor steps through, in the console's order: main, stream, the auxes, the
 *  groups, the FX returns, the matrix mixes, the headphones. */
export function editorBuses(d: { aux: unknown[]; groups: unknown[]; fx: unknown[]; matrix: unknown[] }): { kind: BusKind; index: number }[] {
  const list = (kind: BusKind, n: number) => Array.from({ length: n }, (_, k) => ({ kind, index: k + 1 }));
  return [{ kind: "main", index: 1 }, { kind: "stream", index: 1 }, ...list("aux", d.aux.length), ...list("group", d.groups.length), ...list("fx", d.fx.length), ...list("matrix", d.matrix.length), { kind: "headphones", index: 1 }];
}

/** The bus `step` places on from (`kind`, `index`) in `list`, wrapping round. */
export function stepBus(list: readonly { kind: BusKind; index: number }[], kind: BusKind, index: number, step: number): { kind: BusKind; index: number } | null {
  if (!list.length) return null;
  const at0 = list.findIndex((b) => b.kind === kind && b.index === index);
  return list[((at0 < 0 ? 0 : at0 + step) % list.length + list.length) % list.length]!;
}

// ---- Commands ----

/** EQ band `i` (from 0) of a bus changed. */
export const busEqBandCmd = (kind: BusKind, index: number, i: number, patch: Partial<EqBand>): CantorCommand => busCmd(kind, index, { eq: at(i, patch) });

/** A bus's EQ point dragged to (`x`, `y`) on the graph: the band's frequency and gain. */
export function busDragCmd(kind: BusKind, index: number, p: Pick<EqPoint, "band">, x: number, y: number): CantorCommand {
  return busEqBandCmd(kind, index, Math.max(0, p.band), { freq: roundFreq(freqOfX(x)), gain: gainOfY(y) });
}

/** A double-click on a bus's EQ point: the band on or off. */
export function busTogglePointCmd(kind: BusKind, index: number, eq: readonly EqBand[], p: Pick<EqPoint, "band">): CantorCommand {
  return busEqBandCmd(kind, index, Math.max(0, p.band), { on: !(eq[p.band]?.on ?? true) });
}

/** A bus's EQ points (its bands; a bus has no low or high cut). */
export function busEqPoints(b: Pick<BusDetail, "eq" | "eqOn">): EqPoint[] {
  return eqPoints({ eq: b.eq, eqOn: b.eqOn, hpf: 0, lpf: 0, hpfLast: 80, lpfLast: 12000 }).filter((p) => p.band >= 0);
}

/** Graphic EQ band `k` (from 0) set to `db` (within ±15, steps of 0.5 dB). */
export function geqBandCmd(kind: BusKind, index: number, k: number, db: number): CantorCommand {
  return busCmd(kind, index, { geq: { gains: at(k, geqStep(db)) } });
}

/** The graphic EQ on or off. */
export const geqOnCmd = (kind: BusKind, index: number, on: boolean): CantorCommand => busCmd(kind, index, { geq: { on } });

/** A gain as a graphic EQ band takes it: within ±15 dB, steps of 0.5 dB. */
export const geqStep = (db: number) => clamp(Math.round(db * 2) / 2, -GEQ_RANGE, GEQ_RANGE);

/** A matrix's source `src` changed (on, level). The whole list is sent when the desk holds
 *  fewer sources than that place (a patch can't set a place past the end). */
export function matrixSourceCmd(index: number, sources: readonly MatrixSource[], src: Pick<MatrixSource, "i">, patch: { on?: boolean; level?: number }, held = sources.length): CantorCommand {
  if (src.i < held) return busCmd("matrix", index, { sources: at(src.i, patch) });
  const full = sources.map((s) => (s.i === src.i ? { on: s.on, level: s.level, ...patch } : { on: s.on, level: s.level }));
  return busCmd("matrix", index, { sources: full });
}

/** How many sources the desk holds for a matrix (its `sources` as kept). */
export function heldSources(desk: unknown, index: number): number {
  return arr(obj(arr(obj(obj(desk).settings).matrix)[index - 1]).sources).length;
}

/** A source's level from a fader: on above −∞, off at the bottom (the level kept). */
export function sourceLevel(db: number): { on: boolean; level: number } {
  return db > OFF_DB ? { on: true, level: db } : { on: false, level: OFF_DB };
}

// ---- Words ----

/** A source's name on the desk ("Main", "Wedge DS", "Drums"), from the desk's bus names. */
export function sourceName(src: Pick<MatrixSource, "kind" | "index">, names: { main: string; aux: string[]; groups: string[]; fx: string[] }): string {
  switch (src.kind) {
    case "main":
      return names.main;
    case "aux":
      return names.aux[src.index - 1] ?? busDefaultName("aux", src.index);
    case "group":
      return names.groups[src.index - 1] ?? busDefaultName("group", src.index);
    case "fx":
      return names.fx[src.index - 1] ?? busDefaultName("fx", src.index);
  }
}

/** A source's short code (LR, A3, G2, FX1). */
export const sourceCode = (src: Pick<MatrixSource, "kind" | "index">) => (src.kind === "main" ? "LR" : src.kind === "aux" ? `A${src.index}` : src.kind === "group" ? `G${src.index}` : `FX${src.index}`);

/** A band's frequency as its label shows it ("31.5", "1k", "12.5k"). */
export function geqLabel(f: number): string {
  if (f >= 1000) return `${String(Math.round(f / 100) / 10).replace(/\.0$/, "")}k`;
  return String(f);
}

/** What a matrix mix takes, in words ("Main, Lobby feed −6 dB"; "Nothing"). */
export function matrixSummary(sources: readonly MatrixSource[], names: Parameters<typeof sourceName>[1]): string {
  const on = sources.filter((s) => s.on && s.level > OFF_DB);
  if (!on.length) return "Nothing";
  return on.map((s) => `${sourceName(s, names)}${Math.abs(s.level) >= 0.05 ? ` ${s.level > 0 ? "+" : "−"}${Math.abs(Math.round(s.level * 10) / 10)} dB` : ""}`).join(", ");
}

// ---- The graphic EQ's response (the EQ graph's 600 × 200 box) ----

/** The graphic EQ's response in dB at `f` Hz: a bell a band (off: flat). */
export function geqResponseDb(g: GeqView, f: number): number {
  if (!g.on) return 0;
  return responseDb({ on: true, bands: GEQ_BANDS.map((bf, k) => ({ on: true, shape: "peak", freq: bf, gain: g.gains[k] ?? 0, q: GEQ_Q })), hpf: 0, lpf: 0 }, f);
}

/** The graphic EQ's response as a path in the 600 × 200 box (as `eqPath` draws, ±15 dB). */
export function geqPath(g: GeqView, step = 4): string {
  let d = "";
  for (let x = 0; x <= EQ_W; x += step) {
    const y = EQ_H / 2 - geqResponseDb(g, 20 * Math.pow(1000, x / EQ_W)) * 6.2;
    d += `${x ? " L" : "M"}${x} ${Math.round(Math.max(2, Math.min(EQ_H - 2, y)))}`;
  }
  return d;
}

/** A graphic EQ band's gain at `y` (0–1 down its slider), within ±15 dB in steps of 0.5. */
export const geqGainOfY = (y: number) => geqStep((0.5 - clamp(y, 0, 1)) * 2 * GEQ_RANGE);
/** Down a band's slider (0–1) for a gain. */
export const geqYOfGain = (db: number) => 0.5 - clamp(db, -GEQ_RANGE, GEQ_RANGE) / (2 * GEQ_RANGE);

/** The colours a bus can take (the console's palette; "" for none). */
export const BUS_COLORS = ["", "#247a76", "#3b5ba0", "#7a5bd6", "#8b4fa8", "#b8456b", "#b8364a", "#9a5f1a", "#2f7d6b", "#4a6e8a", "#6b6f7a"];
