// The desk's meters on the Console: the meters socket (`/api/v1/cantor/meters`, about 20
// binary frames a second: protocol README, "Cantor", meters socket) read into levels by key,
// and drawn smoothly: one requestAnimationFrame loop moves every registered meter bar
// straight in the DOM (no re-render), rising at once and falling back gently (`ballistics`).
//
// Keys: `ch:N` (channel N's output, after its fader), `chin:N` (its input), `chgr:N` (its
// largest gain reduction: gate, compressor, limiter, de-esser), `out:J` (internal bus channel
// J, as a bus strip's `meter` names it), `busgr:P` (bus P's largest gain reduction: compressor,
// limiter), `late:N` / `buslate:P` (blocks passed on dry because the plugins didn't finish in
// time: running counts since the desk started; `lateNow` says while one grows), `lufs:P:I`
// (bus P's loudness, I: 0 momentary, 1 short-term, 2 integrated; main always, place 0, and the
// stream bus, place 41; another bus once its `loudness` is on: `lufsKey`). P is the bus's place
// in the engine's per-bus lists (`bus_gr`, `bus_late`, `bus_lufs`: `busPlace`).
// A key with an offset (`ch:3+-6`) draws its base's level
// moved by that many dB (a send's estimated level). The RTA (`rta`: a channel's spectrum, 120
// bands) comes while one is asked for (`rta(n)`) and goes to its listeners as it arrives.

import { ballistics, meterHeight } from "./law";

/** A frame's section: its name, values per row, and the values in dB (null: off). */
export interface MeterSection {
  name: string;
  cols: number;
  values: (number | null)[];
}

const MAGIC = [0x43, 0x4d, 0x54, 0x52]; // "CMTR"
const OFF = -1440;

/** Decodes a meters frame (null: not one, or cut short). */
export function decodeMeters(buf: ArrayBuffer): { sequence: bigint; sections: MeterSection[] } | null {
  const b = new DataView(buf);
  if (b.byteLength < 16 || MAGIC.some((m, i) => b.getUint8(i) !== m) || b.getUint8(4) !== 1) return null;
  const count = b.getUint8(5);
  const sequence = b.getBigUint64(8, true);
  const dec = new TextDecoder();
  let at = 16;
  const sections: MeterSection[] = [];
  try {
    for (let s = 0; s < count; s++) {
      const len = b.getUint8(at);
      at += 1;
      if (at + len > b.byteLength) return null;
      const name = dec.decode(new Uint8Array(buf, at, len));
      at += len;
      const rows = b.getUint16(at, true);
      const cols = b.getUint8(at + 2);
      at += 3;
      const n = rows * cols;
      if (at + n * 2 > b.byteLength) return null;
      const values: (number | null)[] = new Array(n);
      for (let i = 0; i < n; i++) {
        const v = b.getInt16(at, true);
        values[i] = v <= OFF ? null : v / 10;
        at += 2;
      }
      sections.push({ name, cols, values });
    }
  } catch {
    return null;
  }
  return { sequence, sections };
}

/** A bus's place in the engine's per-bus meters (`bus_gr`, `bus_late`, `bus_lufs`: 43 places): 0 main,
 *  1–16 aux, 17–24 groups, 25–32 matrix, 33–40 FX, 41 stream, 42 headphones; null for anything
 *  else. */
export function busPlace(kind: string, index = 1): number | null {
  const within = (n: number) => Number.isInteger(index) && index >= 1 && index <= n;
  switch (kind) {
    case "main":
      return 0;
    case "aux":
      return within(16) ? index : null;
    case "group":
      return within(8) ? 16 + index : null;
    case "matrix":
      return within(8) ? 24 + index : null;
    case "fx":
      return within(8) ? 32 + index : null;
    case "stream":
      return 41;
    case "headphones":
      return 42;
    default:
      return null;
  }
}

/** The places of `busPlace`. */
export const BUS_PLACES = 43;

/** The three loudness readings of a bus (EBU R128): momentary (400 ms), short-term (3 s),
 *  integrated (since the last loudness reset). */
export const LUFS_PARTS = ["momentary", "short-term", "integrated"] as const;

/** The meters key of bus place `place`'s loudness reading `part` (0 momentary, 1 short-term,
 *  2 integrated). */
export const lufsKey = (place: number, part: 0 | 1 | 2) => `lufs:${place}:${part}`;

/** The late counts wrap at this on the wire (protocol `CANTOR_METERS_COUNT_WRAP`). */
export const LATE_WRAP = 3000;

/** How long a late warning stays after its count stops growing, ms. */
export const LATE_HOLD_MS = 3000;

/** A late count as last read: the count, when it last grew, and the blocks added since it
 *  started growing this time. */
export interface LateTrack {
  count: number;
  grewAt: number | null;
  added: number;
}

/** Whether `t` warns at `now`: its count grew less than `LATE_HOLD_MS` ago. */
export const lateNow = (t: LateTrack | undefined, now: number): boolean => !!t && t.grewAt !== null && now - t.grewAt < LATE_HOLD_MS;

/** A late count's next reading (`count` at `now`): a count that grew since the last reading
 *  warns (never one that is merely not zero; the first reading only sets the baseline). */
export function trackLate(prev: LateTrack | undefined, count: number, now: number): LateTrack {
  const c = Math.round(count);
  if (!prev) return { count: c, grewAt: null, added: 0 };
  const grew = (((c - prev.count) % LATE_WRAP) + LATE_WRAP) % LATE_WRAP;
  if (grew > 0) return { count: c, grewAt: now, added: (lateNow(prev, now) ? prev.added : 0) + grew };
  return { ...prev, count: c };
}

/** The levels a frame gives, by key (dBFS; gain reduction in dB, positive). */
export function levelsOf(sections: readonly MeterSection[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const s of sections) {
    if (!s.cols) continue;
    const rows = Math.floor(s.values.length / s.cols);
    if (s.name === "ch") {
      for (let r = 0; r < rows; r++) {
        const row = s.values.slice(r * s.cols, (r + 1) * s.cols);
        const n = r + 1;
        // [in peak, in RMS, out peak, out RMS, gate GR, comp GR, limiter GR, …]
        out.set(`chin:${n}`, row[0] ?? -Infinity);
        out.set(`ch:${n}`, row[2] ?? -Infinity);
        let gr = 0;
        for (const v of row.slice(4)) if (v !== null) gr = Math.max(gr, Math.abs(v));
        out.set(`chgr:${n}`, gr);
      }
    } else if (s.name === "out") {
      for (let r = 0; r < rows; r++) out.set(`out:${r}`, s.values[r * s.cols] ?? -Infinity);
    } else if (s.name === "late" || s.name === "bus_late") {
      // Blocks whose plugins didn't finish in time (passed on dry), running counts: per input
      // channel (`late:N`, from 1; a linked pair's on its first), per bus place (`buslate:P`,
      // `busPlace`). One row of them, or a row each.
      const key = s.name === "bus_late" ? "buslate" : "late";
      const first = s.name === "bus_late" ? 0 : 1;
      const list = rows === 1 ? s.values : Array.from({ length: rows }, (_, r) => s.values[r * s.cols] ?? null);
      list.forEach((v, i) => out.set(`${key}:${i + first}`, v ?? 0));
    } else if (s.name === "bus_gr") {
      // Per bus place (`busPlace`): [compressor GR, limiter GR]; the larger shows.
      for (let r = 0; r < rows; r++) {
        let gr = 0;
        for (const v of s.values.slice(r * s.cols, (r + 1) * s.cols)) if (v !== null) gr = Math.max(gr, Math.abs(v));
        out.set(`busgr:${r}`, gr);
      }
    } else if (s.name === "bus_lufs") {
      // Per bus place (`busPlace`): momentary, short-term, integrated (LUFS); off where the bus
      // isn't metered (or nothing was measured yet).
      for (let r = 0; r < rows; r++) for (let i = 0; i < Math.min(3, s.cols); i++) out.set(lufsKey(r, i as 0 | 1 | 2), s.values[r * s.cols + i] ?? -Infinity);
    }
  }
  return out;
}

/** How a registered element shows its key: its height is the level (`level`), the gain
 *  reduction (`gr`; `grWidth`: its width), or what is above the level (`cover`: a mask over a
 *  full-height bar). */
export type MeterLook = "level" | "gr" | "grWidth" | "cover";

/** A key's base and offset: `ch:3+-6` → [`ch:3`, −6]. */
export function splitKey(key: string): [string, number] {
  const at = key.indexOf("+");
  if (at < 0) return [key, 0];
  const off = Number(key.slice(at + 1));
  return [key.slice(0, at), Number.isFinite(off) ? off : 0];
}

/** The RTA's bands in a frame (`rta`, one row), or null when it has none. */
export function rtaOf(sections: readonly MeterSection[]): (number | null)[] | null {
  const s = sections.find((x) => x.name === "rta");
  return s && s.values.length ? s.values : null;
}

/** The largest reduction a GR bar shows, dB. */
const GR_FULL = 20;

/** A GR bar's height (0–1). */
export const grHeight = (db: number) => Math.min(1, Math.max(0, db) / GR_FULL);

/** The meters: their levels by key and the bars drawing them. */
export class Meters {
  private targets = new Map<string, number>();
  private shown = new Map<string, number>();
  private bars = new Map<HTMLElement, { key: string; look: MeterLook }>();
  private raf = 0;
  private last = 0;
  private ws: WebSocket | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private url: (() => string) | null = null;
  /** The socket delivers frames. */
  live = false;
  /** The channel whose spectrum is asked for (null: none): the latest wanted still wanted. */
  private rtaChannel: number | null = null;
  private rtaWants: { n: number }[] = [];
  private rtaListeners = new Set<(bands: (number | null)[] | null, n: number | null) => void>();

  /** Wants channel `n`'s spectrum until the returned function is called (the latest want wins;
   *  the socket is told whenever the channel changes, and again when it opens). */
  wantRta(n: number): () => void {
    const w = { n };
    this.rtaWants.push(w);
    this.applyRta();
    return () => {
      const i = this.rtaWants.indexOf(w);
      if (i >= 0) this.rtaWants.splice(i, 1);
      this.applyRta();
    };
  }

  /** The channel whose spectrum comes now (null: none). */
  get rtaNow(): number | null {
    return this.rtaChannel;
  }

  private applyRta() {
    const n = this.rtaWants.at(-1)?.n ?? null;
    if (n === this.rtaChannel) return;
    this.rtaChannel = n;
    this.sendRta();
    for (const l of this.rtaListeners) l(null, n);
  }

  /** Calls `fn` with each frame's RTA bands and their channel (null bands: none now); the
   *  returned function stops. */
  onRta(fn: (bands: (number | null)[] | null, n: number | null) => void): () => void {
    this.rtaListeners.add(fn);
    return () => this.rtaListeners.delete(fn);
  }

  /** Takes a frame's RTA (the socket's, or a test's). */
  takeRta(bands: (number | null)[] | null) {
    if (this.rtaChannel === null) return;
    for (const l of this.rtaListeners) l(bands, this.rtaChannel);
  }

  private sendRta() {
    const ws = this.ws;
    if (ws && ws.readyState === 1) ws.send(JSON.stringify({ rta: this.rtaChannel }));
  }

  /** The late counts as last read, by key (`late:N`, `buslate:P`). */
  private late = new Map<string, LateTrack>();

  /** Takes a frame's levels (the socket's, or a test's) at `now` (ms). */
  take(levels: Map<string, number>, now = typeof performance === "undefined" ? Date.now() : performance.now()) {
    for (const [k, v] of levels) {
      if (k.startsWith("late:") || k.startsWith("buslate:")) this.late.set(k, trackLate(this.late.get(k), v, now));
      else this.targets.set(k, v);
    }
    this.kick();
  }

  /** Blocks `key`'s plugins passed on dry while its late count is growing (it grew in the last
   *  `LATE_HOLD_MS`), or 0: no warning. */
  lateNow(key: string, now = typeof performance === "undefined" ? Date.now() : performance.now()): number {
    const t = this.late.get(key);
    return lateNow(t, now) ? Math.max(1, t!.added) : 0;
  }

  /** Everything back to silence (the socket closed, the desk stopped): the late counts start
   *  again from the next reading (a new desk counts from 0). */
  silence() {
    this.targets.clear();
    this.late.clear();
    this.kick();
  }

  /** Draws `key` in `el` (its height); the returned function stops. */
  register(el: HTMLElement, key: string, look: MeterLook = "level"): () => void {
    this.bars.set(el, { key, look });
    this.paint(el, key, look);
    this.kick();
    return () => this.bars.delete(el);
  }

  /** The latest value the desk gave for `key` (no ballistics), or 0. */
  value(key: string): number {
    return this.targets.get(key) ?? 0;
  }

  /** A reading as the desk last gave it (no ballistics), −∞ while there is none: the LUFS
   *  read-outs (`lufsKey`), which are the desk's measurements, never a meter bar's fall. */
  reading(key: string): number {
    return this.targets.get(key) ?? -Infinity;
  }

  /** Forgets every bus's integrated loudness (`lufs:P:2`) until the desk sends it again (after a
   *  loudness reset the desk sends none until it has measured again): "—" at once. */
  forgetIntegrated() {
    for (const k of [...this.targets.keys()]) if (k.startsWith("lufs:") && k.endsWith(":2")) this.targets.delete(k);
  }

  /** The level shown now for `key` (tests, read-outs); a key with an offset adds it. */
  level(key: string): number {
    const [base, off] = splitKey(key);
    return (this.shown.get(base) ?? -Infinity) + off;
  }

  private kick() {
    if (this.raf || typeof requestAnimationFrame === "undefined") return;
    this.last = performance.now();
    this.raf = requestAnimationFrame((t) => this.frame(t));
  }

  private frame(now: number) {
    this.raf = 0;
    const dt = now - this.last;
    this.last = now;
    let moving = false;
    const keys = new Set([...this.targets.keys(), ...this.shown.keys()]);
    for (const k of keys) {
      const target = this.targets.get(k) ?? -Infinity;
      const prev = this.shown.get(k) ?? -Infinity;
      const gr = k.startsWith("chgr:");
      // Gain reduction falls back faster than a level (it follows the compressor's release).
      const next = prev === -Infinity && target === -Infinity ? -Infinity : ballistics(prev === -Infinity ? -100 : prev, target === -Infinity ? -100 : target, dt, gr ? 40 : 24);
      const settled = next <= -100 ? -Infinity : next;
      if (settled !== prev) moving = true;
      if (settled === -Infinity && target === -Infinity) this.shown.delete(k);
      else this.shown.set(k, settled);
    }
    for (const [el, b] of this.bars) this.paint(el, b.key, b.look);
    if (moving && this.bars.size) this.raf = requestAnimationFrame((t) => this.frame(t));
  }

  private paint(el: HTMLElement, key: string, look: MeterLook) {
    const v = this.level(key);
    const h = look === "gr" || look === "grWidth" ? grHeight(v) : meterHeight(v);
    const pct = `${((look === "cover" ? 1 - h : h) * 100).toFixed(1)}%`;
    if (look === "grWidth") el.style.width = pct;
    else el.style.height = pct;
  }

  /** Opens the meters socket at `url()` (again after it drops, until `stop`). */
  start(url: () => string) {
    this.url = url;
    if (!this.ws && !this.timer) this.open();
  }

  stop() {
    this.url = null;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.live = false;
    this.silence();
  }

  private open() {
    if (!this.url) return;
    let ws: WebSocket;
    try {
      ws = new WebSocket(socketUrl(this.url()));
    } catch {
      this.schedule();
      return;
    }
    ws.binaryType = "arraybuffer";
    this.ws = ws;
    ws.onopen = () => {
      if (this.ws === ws && this.rtaChannel !== null) this.sendRta();
    };
    ws.onmessage = (e) => {
      if (this.ws !== ws || !(e.data instanceof ArrayBuffer)) return;
      const f = decodeMeters(e.data);
      if (!f) return;
      this.attempt = 0;
      this.live = true;
      this.take(levelsOf(f.sections));
      if (this.rtaChannel !== null) this.takeRta(rtaOf(f.sections));
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.live = false;
      this.silence();
      this.schedule();
    };
  }

  private schedule() {
    if (!this.url || this.timer) return;
    const wait = Math.min(5000, 500 * 2 ** this.attempt++);
    this.timer = setTimeout(() => {
      this.timer = null;
      this.open();
    }, wait);
  }
}

/** A REST URL as a WebSocket URL (`http` → `ws`, `https` → `wss`). */
export function socketUrl(restUrl: string): string {
  const u = new URL(restUrl);
  u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
  return u.toString();
}

/** A socket's URL with this window's site session as `?session=` (a browser's WebSocket can't
 *  send the session header); unchanged without one. */
export function withSession(url: string, session: string | null | undefined): string {
  if (!session) return url;
  const u = new URL(url);
  u.searchParams.set("session", session);
  return u.toString();
}

/** The Console's meters (one socket per connection: `ConsolePage` starts and stops it). */
export const meters = new Meters();

/** Svelte action: `use:meterBar={"ch:3"}` (or `{key, look: "gr"}`) draws that key's level as the element's height. */
export function meterBar(el: HTMLElement, arg: string | { key: string; look?: MeterLook }) {
  const norm = (a: typeof arg) => (typeof a === "string" ? { key: a, look: "level" as MeterLook } : { key: a.key, look: a.look ?? "level" });
  let a = norm(arg);
  let off = meters.register(el, a.key, a.look);
  return {
    update(next: typeof arg) {
      const b = norm(next);
      if (b.key === a.key && b.look === a.look) return;
      off();
      a = b;
      off = meters.register(el, a.key, a.look);
    },
    destroy() {
      off();
    },
  };
}
