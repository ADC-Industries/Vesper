// The fader law (the owner's design, CantorConsoleB): where each dB mark sits on a fader's
// 0–100 travel, the read-out by the same law as the printed scale, and the meters' scale.
// Pure (unit tested).

/** The desk's "off" level: a fader at or below it is −∞ (IDN: −144 and below is off). */
export const OFF_DB = -144;

/** The loudest a fader goes, dB. */
export const MAX_DB = 10;

/** [travel 0–100, dB] from the top: the scale printed beside every fader. Below −50 dB the
 *  last stretch runs to −∞ at the bottom. */
export const LAW: readonly (readonly [number, number])[] = [
  [100, 10],
  [91, 5],
  [80, 0],
  [69, -5],
  [58, -10],
  [47, -15],
  [36, -20],
  [24.5, -25],
  [13, -30],
  [6, -40],
  [3, -50],
];

/** The bottom stretch (travel 0–3) runs from −90 dB to −50 dB; travel 0 itself is off. */
const BOTTOM_DB = -90;

/** A fader's travel (0–100) for a level in dB. */
export function dbToTravel(db: number): number {
  if (!Number.isFinite(db) || db <= OFF_DB) return 0;
  if (db >= MAX_DB) return 100;
  for (let i = 0; i < LAW.length - 1; i++) {
    const [v1, d1] = LAW[i]!;
    const [v2, d2] = LAW[i + 1]!;
    if (db <= d1 && db >= d2) return v2 + ((v1 - v2) * (db - d2)) / (d1 - d2);
  }
  // Under −50 dB: the bottom stretch, down to (but not reaching) travel 0.
  const [v, d] = LAW[LAW.length - 1]!;
  if (db <= BOTTOM_DB) return 0.01;
  return Math.max(0.01, (v * (db - BOTTOM_DB)) / (d - BOTTOM_DB));
}

/** The level in dB for a fader's travel (0: off, [`OFF_DB`]). */
export function travelToDb(t: number): number {
  if (!Number.isFinite(t) || t <= 0) return OFF_DB;
  if (t >= 100) return MAX_DB;
  for (let i = 0; i < LAW.length - 1; i++) {
    const [v1, d1] = LAW[i]!;
    const [v2, d2] = LAW[i + 1]!;
    if (t <= v1 && t >= v2) return d2 + ((d1 - d2) * (t - v2)) / (v1 - v2);
  }
  const [v, d] = LAW[LAW.length - 1]!;
  return BOTTOM_DB + ((d - BOTTOM_DB) * t) / v;
}

/** A level rounded as the desk shows it: tenths near 0 dB, whole dB further down. */
export function roundDb(db: number): number {
  if (db <= OFF_DB) return OFF_DB;
  return Math.abs(db) < 20 ? Math.round(db * 10) / 10 : Math.round(db);
}

/** `+4.5`, `0.0`, `−12`, `−∞` (a real minus sign). */
export function dbText(db: number): string {
  if (!Number.isFinite(db) || db <= OFF_DB) return "−∞";
  const r = roundDb(db);
  const abs = Math.abs(r);
  const body = abs < 20 ? abs.toFixed(1) : String(abs);
  if (r > 0) return `+${body}`;
  if (r < 0) return `−${body}`;
  return body;
}

/** The scale's marks: their text and travel (0–100), from the top, then −∞ at the bottom. */
export const SCALE: readonly { text: string; travel: number; zero: boolean }[] = [
  ...LAW.map(([v, d]) => ({ text: d > 0 ? `+${d}` : String(Math.abs(d)), travel: v, zero: d === 0 })),
  { text: "∞", travel: 0, zero: false },
];

/** The small ticks between the scale's marks: every dB from +9 to −29 not on a mark, −35, −45. */
export const TICKS: readonly number[] = (() => {
  const out: number[] = [];
  for (let d = 9; d > -30; d--) if (d % 5) out.push(dbToTravel(d));
  out.push(dbToTravel(-35), dbToTravel(-45));
  return out;
})();

/** A fader nudged by `step` dB (the arrow keys): from off, the first step lands at −60 dB. */
export function nudgeDb(db: number, step: number): number {
  if (db <= OFF_DB) return step > 0 ? -60 : OFF_DB;
  const next = roundDb(db + step);
  if (next < -90) return OFF_DB;
  return Math.min(MAX_DB, next);
}

/** The meters' floor, dBFS: quieter shows nothing. */
export const METER_FLOOR = -60;

/** A meter's height (0–1) for a level in dBFS: −60 at the bottom, 0 dBFS at the top. */
export function meterHeight(dbfs: number): number {
  if (!Number.isFinite(dbfs) || dbfs <= METER_FLOOR) return 0;
  return Math.min(1, (dbfs - METER_FLOOR) / -METER_FLOOR);
}

/**
 * A meter's shown level after `dtMs`: it rises at once to a louder `target` and falls back at
 * `fallDbPerS` (the eye follows the peaks; quiet passages don't flicker).
 */
export function ballistics(shown: number, target: number, dtMs: number, fallDbPerS = 24): number {
  if (target >= shown) return target;
  const fell = shown - (fallDbPerS * Math.max(0, dtMs)) / 1000;
  return Math.max(target, fell);
}
