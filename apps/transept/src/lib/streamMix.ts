// The stream mix strip's logic (no Svelte): the fader's travel against dB, the scale, meter
// heights, the sources' names, the solo banner and the Config ▸ Stream sound choices.
// The server's routes: `/api/v1/transept/sound…` (protocol README, "Stream mix").

import type {
  OutputLimiter,
  PutTranseptSoundSource,
  TranseptCameraEntry,
  TranseptInputEntry,
  TranseptSoundKind,
  TranseptSoundLevel,
  TranseptSoundSource,
} from "$protocol";

/** The fader's floor: at or under it the source is silent (the server's `TRANSEPT_SOUND_MIN_DB`). */
export const MIN_DB = -60;
/** The top of the fader's travel (the server allows up to +12; the strip stops here). */
export const MAX_DB = 10;
/** At most this many sources (the server's `TRANSEPT_MAX_SOUND_SOURCES`). */
export const MAX_SOURCES = 8;
/** At most this many cameras and inputs carry sound (the engine's limit). */
export const MAX_TAPPED = 7;

/** The lowest ceiling of the output limiter, dBFS (the server's `OUTPUT_LIMITER_MIN_DB`); the
 *  highest is 0. */
export const LIMITER_MIN_DB = -24;

/** `now` with a change, its ceiling kept in range and to 0.1 dB. */
export function limiterWith(now: OutputLimiter, change: Partial<OutputLimiter>): OutputLimiter {
  const to = { ...now, ...change };
  return { on: to.on, ceilingDb: Math.min(0, Math.max(LIMITER_MIN_DB, Math.round(to.ceilingDb * 10) / 10)) };
}

/** Fader travel (0–100) against dB, as the owner's design scales it: 0 dB at 80. */
const CURVE: [number, number][] = [
  [0, MIN_DB],
  [13, -30],
  [36, -20],
  [58, -10],
  [69, -5],
  [80, 0],
  [91, 5],
  [100, MAX_DB],
];

/** dB → fader travel, 0–100. */
export function dbToPos(db: number): number {
  if (!Number.isFinite(db) || db <= MIN_DB) return 0;
  if (db >= MAX_DB) return 100;
  for (let i = 1; i < CURVE.length; i++) {
    const [p1, d1] = CURVE[i]!;
    if (db <= d1) {
      const [p0, d0] = CURVE[i - 1]!;
      return p0 + ((db - d0) / (d1 - d0)) * (p1 - p0);
    }
  }
  return 100;
}

/** Fader travel → dB, to a tenth (snapped to 0 dB within half a step of it). */
export function posToDb(pos: number): number {
  const p = Math.min(100, Math.max(0, pos));
  if (p <= 0) return MIN_DB;
  if (Math.abs(p - 80) < 0.5) return 0;
  for (let i = 1; i < CURVE.length; i++) {
    const [p1, d1] = CURVE[i]!;
    if (p <= p1) {
      const [p0, d0] = CURVE[i - 1]!;
      return Math.round((d0 + ((p - p0) / (p1 - p0)) * (d1 - d0)) * 10) / 10;
    }
  }
  return MAX_DB;
}

/** The marks beside a fader: label and travel (the design's: +5, 0, 5, 10, 20, 30, ∞). */
export const SCALE: { label: string; pos: number; zero: boolean }[] = [
  { label: "+5", pos: 91, zero: false },
  { label: "0", pos: 80, zero: true },
  { label: "5", pos: 69, zero: false },
  { label: "10", pos: 58, zero: false },
  { label: "20", pos: 36, zero: false },
  { label: "30", pos: 13, zero: false },
  { label: "∞", pos: 0, zero: false },
];

/** A fader's level for people: "−6.0 dB", "0 dB", "−∞". */
export function dbText(db: number): string {
  if (db <= MIN_DB) return "−∞";
  if (db === 0) return "0 dB";
  const v = Math.abs(db).toFixed(1);
  return `${db < 0 ? "−" : "+"}${v} dB`;
}

/** A meter's height (percent of the fader's travel) for a dBFS level. */
export function meterHeight(dbfs: number | undefined): number {
  if (dbfs === undefined) return 0;
  return Math.round(dbToPos(dbfs) * 10) / 10;
}

/** A meter's colour band for a dBFS peak: green, then yellow from −9, red from −3. */
export function meterZone(dbfs: number | undefined): "ok" | "hot" | "clip" {
  if (dbfs === undefined || dbfs < -9) return "ok";
  return dbfs < -3 ? "hot" : "clip";
}

/** The meters of the last `transeptSoundLevels`, by source ID (`master`, `monitor` too). */
export function levelsById(levels: readonly TranseptSoundLevel[]): Map<string, TranseptSoundLevel> {
  return new Map(levels.map((l) => [l.id, l]));
}

type Named = { cameras: readonly Pick<TranseptCameraEntry, "id" | "name">[]; inputs: readonly Pick<TranseptInputEntry, "id" | "name">[] };

/** A source's name in the strip: Vesper, the camera's or input's name, "Sound card". */
export function sourceName(s: Pick<TranseptSoundSource, "kind" | "target" | "device">, t: Named): string {
  switch (s.kind) {
    case "vesper":
      return "Vesper";
    case "card":
      return "Sound card";
    case "camera":
      return t.cameras.find((c) => c.id === s.target)?.name ?? "Removed camera";
    case "input":
      return t.inputs.find((i) => i.id === s.target)?.name ?? "Removed input";
  }
}

/** The desk bus the vertical version takes while Cantor mixes the stream, unless an admin chose another (the server's `TRANSEPT_CANTOR_VERTICAL_BUS`). */
export const CANTOR_VERTICAL_BUS = "matrix:1";

/** A desk bus for people: "Stream bus", "Main", "Matrix 2", "Group 3", "Aux 12". */
export function deskBusName(bus: string): string {
  if (bus === "stream") return "Stream bus";
  if (bus === "main") return "Main";
  const [family, n] = bus.split(":");
  const word = family === "matrix" ? "Matrix" : family === "group" ? "Group" : family === "aux" ? "Aux" : null;
  return word && n ? `${word} ${n}` : bus;
}

/** The desk buses the vertical version may take (Config ▸ Stream sound): the matrix mixes first, then main, the groups and the auxes. */
export function deskBusOptions(): { value: string; label: string }[] {
  const out: string[] = [];
  for (let n = 1; n <= 8; n++) out.push(`matrix:${n}`);
  out.push("main");
  for (let n = 1; n <= 8; n++) out.push(`group:${n}`);
  for (let n = 1; n <= 16; n++) out.push(`aux:${n}`);
  return out.map((value) => ({ value, label: deskBusName(value) }));
}

/** The solo banner: "Vesper soloed", "2 soloed", or null when nothing is soloed. */
export function soloText(sources: readonly TranseptSoundSource[], t: Named): string | null {
  const on = sources.filter((s) => s.solo);
  if (on.length === 0) return null;
  if (on.length === 1) return `${sourceName(on[0]!, t)} soloed`;
  return `${on.length} soloed`;
}

/** One line of Config ▸ Stream sound: a source that can be in the mix. */
export type SourceChoice = { key: string; kind: TranseptSoundKind; target?: string; name: string; detail: string };

/** What can be in the mix: Vesper, every camera, every network input, a sound card. */
export function sourceChoices(t: Named & { inputs: readonly Pick<TranseptInputEntry, "id" | "name" | "source">[] }): SourceChoice[] {
  const out: SourceChoice[] = [{ key: "vesper", kind: "vesper", name: "Vesper", detail: "The show's sound: videos, audio cues and audio inputs, as the room hears them" }];
  for (const c of t.cameras) out.push({ key: `camera:${c.id}`, kind: "camera", target: c.id, name: c.name, detail: "The camera's own sound" });
  for (const i of t.inputs) {
    if (i.source.kind === "network") out.push({ key: `input:${i.id}`, kind: "input", target: i.id, name: i.name, detail: "The input's sound" });
  }
  return out;
}

/** The sources in the mix after turning `key` on or off (`card` adds the card with its settings). */
export function toggledSources(
  current: readonly TranseptSoundSource[],
  choice: { key: string; kind: TranseptSoundKind; target?: string },
  on: boolean,
  card?: { device?: string; firstChannel: number },
): PutTranseptSoundSource[] {
  const put = current.filter((s) => s.id !== choice.key).map(toPut);
  if (on) {
    const add: PutTranseptSoundSource = { kind: choice.kind, firstChannel: 0 };
    if (choice.target) add.target = choice.target;
    if (choice.kind === "card" && card) {
      if (card.device) add.device = card.device;
      add.firstChannel = card.firstChannel;
    }
    // Back in its old place, else at the end.
    const at = current.findIndex((s) => s.id === choice.key);
    put.splice(at >= 0 ? at : put.length, 0, add);
  }
  return put;
}

/** A kept source as the `PUT /transept/sound/sources` body has it. */
export function toPut(s: TranseptSoundSource): PutTranseptSoundSource {
  const p: PutTranseptSoundSource = { kind: s.kind, firstChannel: s.firstChannel };
  if (s.target) p.target = s.target;
  if (s.device) p.device = s.device;
  return p;
}

/** Whether another camera or input can still carry sound. */
export function canTapMore(current: readonly TranseptSoundSource[]): boolean {
  return current.filter((s) => s.kind === "camera" || s.kind === "input").length < MAX_TAPPED;
}

/**
 * Sends at most one call per `ms` while a fader moves, always the newest value last (so the
 * server ends on where the fader stopped).
 */
export function throttle<T>(ms: number, send: (v: T) => void, now: () => number = Date.now): { push: (v: T) => void; flush: () => void } {
  let last = -Infinity;
  let pending: { v: T } | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const fire = () => {
    timer = null;
    if (!pending) return;
    const { v } = pending;
    pending = null;
    last = now();
    send(v);
  };
  return {
    push(v: T) {
      pending = { v };
      const wait = last + ms - now();
      if (wait <= 0) {
        if (timer) clearTimeout(timer);
        fire();
      } else if (!timer) {
        timer = setTimeout(fire, wait);
      }
    },
    flush() {
      if (timer) clearTimeout(timer);
      fire();
    },
  };
}
