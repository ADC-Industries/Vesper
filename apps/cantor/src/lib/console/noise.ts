// Noise suppression on a channel or a bus strip (the engine's own): on or off, its kind (for
// speech, 20 ms late, or the low-delay one for steady noise, about 5 ms), how much, and the room
// the low-delay kind has learned. Read from the desk's state, the commands that change it, and
// the words beside it. Pure (unit tested).

import type { CantorCommand } from "$protocol";
import type { BusKind } from "./desk";
import { busAddress, busCmd, channelCmd } from "./commands";

export type NoiseKind = "speech" | "low_delay";

export interface NoiseView {
  on: boolean;
  kind: NoiseKind;
  /** % of the suppressed sound heard (0–100). */
  amount: number;
  /** The low-delay kind has learned this strip's room. */
  learned: boolean;
  /** It is listening to the room now. */
  learning: boolean;
}

/** The strip it is on: a channel or a bus, from 1. */
export interface NoiseStrip {
  kind: "channel" | BusKind;
  index: number;
}

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});

/** A strip's noise suppression from its settings and its entry in the desk's `strips`. */
export function readNoise(desk: unknown, strip: NoiseStrip, settings: unknown): NoiseView {
  const o = obj(settings);
  const list = obj(desk).strips;
  const at = obj((Array.isArray(list) ? list : []).find((s) => obj(s).kind === strip.kind && obj(s).index === strip.index));
  return {
    on: o.denoise === true,
    kind: o.denoise_kind === "low_delay" ? "low_delay" : "speech",
    amount: typeof o.denoise_amount === "number" && Number.isFinite(o.denoise_amount) ? o.denoise_amount : 100,
    learned: typeof at.learned === "boolean" ? at.learned : typeof o.denoise_print === "string" && o.denoise_print !== "",
    learning: at.learning === true,
  };
}

/** A change to a strip's noise suppression (`denoise`, `denoise_kind`, `denoise_amount`). */
export const noiseCmd = (s: NoiseStrip, patch: { denoise?: boolean; denoise_kind?: NoiseKind; denoise_amount?: number }): CantorCommand =>
  s.kind === "channel" ? channelCmd(s.index, patch) : busCmd(s.kind, s.index, patch);

/** Learning a strip's room: `start`, `stop` (used from then on) or `clear` (forgotten). */
export const learnCmd = (s: NoiseStrip, step: "start" | "stop" | "clear"): CantorCommand => ({
  cmd: "denoise_learn",
  body: { ...(s.kind === "channel" ? { channel: s.index } : busAddress(s.kind, s.index).address), step },
});

/** Listening shorter than this isn't kept, s (the engine wants half a second of sound). */
export const LEARN_MIN_S = 2;

export const NOISE_KINDS: { id: NoiseKind; label: string; late: string }[] = [
  { id: "speech", label: "Speech", late: "20 ms" },
  { id: "low_delay", label: "Low delay", late: "about 5 ms" },
];

/** What a kind does, and what it costs on this strip. */
export function noiseHelp(kind: NoiseKind, strip: NoiseStrip["kind"]): string {
  const what =
    kind === "speech"
      ? "For a speaking voice: takes fans, hum and air conditioning out from under it."
      : "For the room and for music: turns steady noise (fans, hum, hiss) down.";
  const late = NOISE_KINDS.find((k) => k.id === kind)!.late;
  const cost =
    strip === "channel"
      ? `Adds ${late}; the other channels are delayed alike.`
      : strip === "stream"
        ? `Cleans the stream and leaves the room as it is. Only the stream mix is ${late} later.`
        : `Only this mix is ${late} later.`;
  return `${what} ${cost}`;
}
