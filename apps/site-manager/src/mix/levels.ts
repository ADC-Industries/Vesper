// The mix page's levels in words and on a fader, and what its two big buttons do. Pure (unit
// tested).

import type { PackChannel, PackMix, PackSend } from "$protocol";

/** Off, dB (protocol `PACK_OFF_DB`). */
export const OFF_DB = -144;
/** The loudest, dB (protocol `PACK_MAX_DB`). */
export const MAX_DB = 10;

/** [travel 0–100, dB] from the top: 0 dB at three quarters, 2.5 % a dB where mixes are made. */
const LAW: readonly (readonly [number, number])[] = [
  [100, 10],
  [75, 0],
  [25, -20],
  [8, -40],
  [1, -60],
];

/** A fader's travel (0–100) for a level. */
export function travelOf(db: number): number {
  if (!(db > OFF_DB)) return 0;
  if (db >= MAX_DB) return 100;
  for (let i = 1; i < LAW.length; i++) {
    const [v1, d1] = LAW[i - 1]!;
    const [v2, d2] = LAW[i]!;
    if (db >= d2) return v2 + ((v1 - v2) * (db - d2)) / (d1 - d2);
  }
  return 1;
}

/** The level at a fader's travel, in tenths of a dB; the very bottom is off. */
export function dbOf(travel: number): number {
  if (travel >= 100) return MAX_DB;
  for (let i = 1; i < LAW.length; i++) {
    const [v1, d1] = LAW[i - 1]!;
    const [v2, d2] = LAW[i]!;
    if (travel >= v2) return Math.round((d2 + ((d1 - d2) * (travel - v2)) / (v1 - v2)) * 10) / 10;
  }
  return OFF_DB;
}

/** A level's read-out ("+2.0", "−3.6"; "Off" when nothing is heard). */
export function dbText(db: number, on = true): string {
  if (!on || db <= OFF_DB) return "Off";
  const r = Math.round(db * 10) / 10;
  return `${r > 0 ? "+" : r < 0 ? "−" : ""}${Math.abs(r).toFixed(1)}`;
}

/** A meter's length (0–100) for a peak in dBFS (null: no sound): −60 to 0. */
export const meterOf = (db: number | null | undefined): number => (db === null || db === undefined ? 0 : Math.max(0, Math.min(100, ((db + 60) / 60) * 100)));

/** A place between left and right in words. */
export function panText(pan: number): string {
  const p = Math.round(Math.abs(pan) * 100);
  return p === 0 ? "Middle" : `${pan < 0 ? "Left" : "Right"} ${p}%`;
}

/** Which channel the musician said is theirs. */
export interface Me {
  n: number;
  name: string;
}

/** The musician's own channel now: the one with that name wherever the desk put it, else the
 *  one in its place (renamed since); null: they haven't said, or it is gone. */
export function findMe(channels: readonly PackChannel[], me: Me | null): PackChannel | null {
  if (!me) return null;
  const at = channels.find((c) => c.n === me.n);
  if (at?.name === me.name) return at;
  const named = channels.filter((c) => c.name === me.name);
  return (named.length === 1 ? named[0] : at) ?? null;
}

/** The channels as the page lists them: the musician's own first. */
export const meFirst = (channels: readonly PackChannel[], me: PackChannel | null): PackChannel[] => (me ? [me, ...channels.filter((c) => c !== me)] : [...channels]);

/** One press of a big button, dB. */
const STEP = 2;
/** "Less everyone else" leaves a channel this quiet where it is, dB. */
const QUIET = -50;
/** Where a channel turned on comes in when its level is off, dB. */
const COMES_IN = -20;

/** "Less everyone else": every other channel that is heard, down a step. */
export function lessOthers(mix: PackMix, me: PackChannel | null): PackSend[] {
  return mix.channels.filter((c) => c.n !== me?.n && c.on && c.level > QUIET).map((c) => ({ n: c.n, level: Math.max(QUIET, c.level - STEP) }));
}

/** "More me": the musician's own channel up a step, on if it was off; at the top already, the
 *  others down instead. */
export function moreMe(mix: PackMix, me: PackChannel): PackSend[] {
  if (!me.on || me.level <= QUIET) return [{ n: me.n, on: true, level: Math.max(me.level, COMES_IN) }];
  if (me.level >= MAX_DB) return lessOthers(mix, me);
  return [{ n: me.n, level: Math.min(MAX_DB, me.level + STEP) }];
}

/** A channel turned off, or on again as it was (audible, if its level was off). */
export const toggled = (c: PackChannel): PackSend => (c.on && c.level > OFF_DB ? { n: c.n, on: false } : { n: c.n, on: true, ...(c.level > OFF_DB ? {} : { level: COMES_IN }) });
