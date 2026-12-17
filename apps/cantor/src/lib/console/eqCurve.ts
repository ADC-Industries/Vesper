// A strip's EQ thumbnail: the EQ's response (its bands, the low and high cut) as an SVG path in
// a 600 × 200 box, 20 Hz to 20 kHz across, 0 dB in the middle, ±15 dB near the edges. Pure
// (unit tested): the bands' response by the usual biquad formulas (RBJ's cookbook), at 48 kHz.

import type { EqView } from "./desk";

const RATE = 48_000;
export const EQ_W = 600;
export const EQ_H = 200;
/** dB per box unit up from the middle (±15 dB fills ±93). */
const PER_DB = 6.2;

type Coef = [number, number, number, number, number, number];

function coefs(shape: string, f: number, gainDb: number, q: number): Coef | null {
  const w = (2 * Math.PI * Math.min(Math.max(f, 10), RATE * 0.49)) / RATE;
  const cos = Math.cos(w);
  const alpha = Math.sin(w) / (2 * Math.max(q, 0.05));
  const A = Math.pow(10, gainDb / 40);
  switch (shape) {
    case "peak":
    case "veq":
      return [1 + alpha * A, -2 * cos, 1 - alpha * A, 1 + alpha / A, -2 * cos, 1 - alpha / A];
    case "low_shelf": {
      const s = 2 * Math.sqrt(A) * alpha;
      return [A * (A + 1 - (A - 1) * cos + s), 2 * A * (A - 1 - (A + 1) * cos), A * (A + 1 - (A - 1) * cos - s), A + 1 + (A - 1) * cos + s, -2 * (A - 1 + (A + 1) * cos), A + 1 + (A - 1) * cos - s];
    }
    case "high_shelf": {
      const s = 2 * Math.sqrt(A) * alpha;
      return [A * (A + 1 + (A - 1) * cos + s), -2 * A * (A - 1 + (A + 1) * cos), A * (A + 1 + (A - 1) * cos - s), A + 1 - (A - 1) * cos + s, 2 * (A - 1 - (A + 1) * cos), A + 1 - (A - 1) * cos - s];
    }
    case "high_pass":
      return [(1 + cos) / 2, -(1 + cos), (1 + cos) / 2, 1 + alpha, -2 * cos, 1 - alpha];
    case "low_pass":
      return [(1 - cos) / 2, 1 - cos, (1 - cos) / 2, 1 + alpha, -2 * cos, 1 - alpha];
    case "notch":
      return [1, -2 * cos, 1, 1 + alpha, -2 * cos, 1 - alpha];
    default:
      return null;
  }
}

/** A biquad's gain at `f` Hz, dB. */
function magDb(c: Coef, f: number): number {
  const w = (2 * Math.PI * f) / RATE;
  const [b0, b1, b2, a0, a1, a2] = c;
  const re = (x0: number, x1: number, x2: number) => x0 + x1 * Math.cos(w) + x2 * Math.cos(2 * w);
  const im = (x1: number, x2: number) => -(x1 * Math.sin(w) + x2 * Math.sin(2 * w));
  const num = Math.hypot(re(b0, b1, b2), im(b1, b2));
  const den = Math.hypot(re(a0, a1, a2), im(a1, a2));
  return 20 * Math.log10(Math.max(num, 1e-9) / Math.max(den, 1e-9));
}

/** The frequency at `x` (0 … EQ_W) across the box, 20 Hz to 20 kHz on a log scale. */
export const freqAt = (x: number) => 20 * Math.pow(1000, x / EQ_W);

/** The response in dB at `f` Hz (the bands while the EQ is on; the cuts always). */
export function responseDb(eq: EqView, f: number): number {
  let db = 0;
  if (eq.on)
    for (const b of eq.bands) {
      if (!b.on) continue;
      const c = coefs(b.shape, b.freq, b.gain, b.q);
      if (c) db += magDb(c, f);
    }
  // The cuts: 12 dB an octave (two passes would be 24; the thumbnail shows the usual slope).
  if (eq.hpf > 0) {
    const c = coefs("high_pass", eq.hpf, 0, 0.707);
    if (c) db += magDb(c, f);
  }
  if (eq.lpf > 0) {
    const c = coefs("low_pass", eq.lpf, 0, 0.707);
    if (c) db += magDb(c, f);
  }
  return db;
}

/** The thumbnail's path (`M0 100 L8 100 …`): flat at 0 dB for an EQ doing nothing. */
export function eqPath(eq: EqView, step = 8): string {
  let d = "";
  for (let x = 0; x <= EQ_W; x += step) {
    const y = EQ_H / 2 - responseDb(eq, freqAt(x)) * PER_DB;
    d += `${x ? " L" : "M"}${x} ${Math.round(Math.max(4, Math.min(EQ_H - 4, y)))}`;
  }
  return d;
}

/** Whether the EQ changes the sound at all (a band boosting or cutting, or a cut on). */
export const eqActive = (eq: EqView) => eq.hpf > 0 || eq.lpf > 0 || (eq.on && eq.bands.some((b) => b.on && (Math.abs(b.gain) >= 0.1 || b.shape === "high_pass" || b.shape === "low_pass" || b.shape === "notch")));
