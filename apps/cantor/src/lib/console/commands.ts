// The Console's desk commands (`PATCH /api/v1/cantor`, the engine's own: protocol README,
// "Cantor"), the fader layers, and the mix the channel faders show (the main mix, or every
// channel's send to one mix: "sends on faders"). Pure (unit tested).

import type { CantorCommand } from "$protocol";
import type { BusKind, BusView, ChannelView, CustomLayer, DeskView, StripRef } from "./desk";
import { OFF_DB } from "./law";

/** A bus as commands address it: its command and address (`{bus: "main"}`, `{group: 2}`, …). */
export function busAddress(kind: BusKind, index: number): { cmd: string; address: Record<string, string | number> } {
  switch (kind) {
    case "main":
      return { cmd: "bus", address: { bus: "main" } };
    case "stream":
      return { cmd: "bus", address: { bus: "stream" } };
    case "headphones":
      return { cmd: "bus", address: { bus: "headphones" } };
    case "aux":
      return { cmd: "bus", address: { bus: index } };
    case "group":
      return { cmd: "group", address: { group: index } };
    case "matrix":
      return { cmd: "matrix", address: { matrix: index } };
    case "fx":
      return { cmd: "fx", address: { fx: index } };
  }
}

/** A channel setting (a merge patch: `{n, …}`). */
export const channelCmd = (n: number, patch: Record<string, unknown>): CantorCommand => ({ cmd: "channel", body: { n, ...patch } });

/** A bus setting (fader, mute, …). */
export function busCmd(kind: BusKind, index: number, patch: Record<string, unknown>): CantorCommand {
  const { cmd, address } = busAddress(kind, index);
  return { cmd, body: { ...address, ...patch } };
}

export const dcaCmd = (index: number, patch: Record<string, unknown>): CantorCommand => ({ cmd: "dca", body: { dca: index, ...patch } });

export const muteGroupCmd = (index: number, on: boolean): CantorCommand => ({ cmd: "mute_group", body: { group: index, on } });

export const clearSoloCmd = (): CantorCommand => ({ cmd: "clear_solo", body: {} });

/** Solo heard after the fader (AFL) or before it (PFL). */
export const soloAflCmd = (afl: boolean): CantorCommand => ({ cmd: "desk", body: { solo_afl: afl } });

/** Recall: without `fade_s` the server uses the snapshot's kept fade. */
export const recallCmd = (name: string): CantorCommand => ({ cmd: "snapshot_recall", body: { name } });

/** Save the desk as it is now as `name` (admins), keeping a fade if given. */
export const saveCmd = (name: string, fadeS?: number): CantorCommand => ({ cmd: "snapshot_save", body: fadeS === undefined ? { name } : { name, fade_s: fadeS } });

export const deleteCmd = (name: string): CantorCommand => ({ cmd: "snapshot_delete", body: { name } });

/** The mix the channel faders show: the main mix, or every channel's send to one mix. */
export type FaderMix = { kind: "main" } | { kind: "aux"; index: number } | { kind: "fx"; index: number } | { kind: "stream" };

/** Mixes whose sends can go on the faders: the auxes, the FX buses and the stream (not the
 *  main mix, groups or matrix mixes: those take no channel sends). */
export const takesSends = (kind: BusKind) => kind === "aux" || kind === "fx" || kind === "stream";

export function sameMix(a: FaderMix, b: FaderMix): boolean {
  return a.kind === b.kind && ("index" in a ? a.index : 0) === ("index" in b ? b.index : 0);
}

export function mixOf(bus: Pick<BusView, "kind" | "index">): FaderMix | null {
  if (bus.kind === "aux" || bus.kind === "fx") return { kind: bus.kind, index: bus.index };
  if (bus.kind === "stream") return { kind: "stream" };
  return null;
}

/** A channel's level on the faders for `mix`: its fader, or its send to that mix (an off send
 *  reads −∞). */
export function channelLevel(c: ChannelView, mix: FaderMix): number {
  switch (mix.kind) {
    case "main":
      return c.fader;
    case "stream":
      return c.stream.on ? c.stream.level : OFF_DB;
    case "aux": {
      const s = c.sends[mix.index - 1];
      return s?.on ? s.level : OFF_DB;
    }
    case "fx": {
      const s = c.fxSends[mix.index - 1];
      return s?.on ? s.level : OFF_DB;
    }
  }
}

/** The command for a channel's level on the faders: its fader, or its send (on while above −∞). */
export function channelLevelCmd(n: number, mix: FaderMix, db: number): CantorCommand {
  const on = db > OFF_DB;
  switch (mix.kind) {
    case "main":
      return channelCmd(n, { fader: db });
    case "stream":
      return channelCmd(n, { stream: { on, level: on ? db : OFF_DB } });
    case "aux":
      return { cmd: "send", body: { n, bus: mix.index, on, level: on ? db : OFF_DB } };
    case "fx": {
      const fx_sends: unknown[] = Array.from({ length: mix.index - 1 }, () => null);
      fx_sends.push({ on, level: on ? db : OFF_DB });
      return channelCmd(n, { fx_sends });
    }
  }
}

/** The mix's name for the banner ("Channel faders are sends to Wedge DS"). */
export function mixName(d: Pick<DeskView, "aux" | "fx" | "stream">, mix: FaderMix): string {
  switch (mix.kind) {
    case "main":
      return "Main";
    case "stream":
      return d.stream.name;
    case "aux":
      return d.aux[mix.index - 1]?.name ?? `Aux ${mix.index}`;
    case "fx":
      return d.fx[mix.index - 1]?.name ?? `FX ${mix.index}`;
  }
}

/** A fader layer: the buttons on the left. */
export interface Layer {
  id: string;
  /** The button's words ("1–16", "DCAs", a custom layer's name). */
  name: string;
  /** Its longer name (the banner, the tooltip). */
  title: string;
  strips: StripRef[];
}

/** The layers: Inputs 1–16, Inputs 17–32 (as many as the desk has), the custom layers, the DCAs. */
export function layersOf(d: Pick<DeskView, "channels" | "dcas" | "layers">): Layer[] {
  const out: Layer[] = [];
  const count = d.channels.length;
  for (let first = 1; first <= count; first += 16) {
    const last = Math.min(count, first + 15);
    out.push({
      id: `in${first}`,
      name: `${first}–${last}`,
      title: `Inputs ${first}–${last}`,
      strips: Array.from({ length: last - first + 1 }, (_, i) => ({ kind: "channel" as const, n: first + i })),
    });
  }
  d.layers.forEach((l: CustomLayer, i) => {
    const strips = l.strips.filter((s) => (s.kind === "channel" ? s.n <= count : s.n <= d.dcas.length));
    if (strips.length) out.push({ id: `custom${i + 1}`, name: l.name, title: l.name, strips });
  });
  if (d.dcas.length) out.push({ id: "dca", name: "DCAs", title: "DCAs", strips: d.dcas.map((x) => ({ kind: "dca" as const, n: x.index })) });
  return out;
}

/** A strip's key (`ch:3`, `dca:2`): the selection, the meters. */
export const stripKey = (s: StripRef) => `${s.kind === "channel" ? "ch" : "dca"}:${s.n}`;

/** The strip after (`step` 1) or before (−1) `key` on `layer`, wrapping round. */
export function stepStrip(layer: Layer, key: string | null, step: number): string | null {
  const keys = layer.strips.map(stripKey);
  if (!keys.length) return null;
  const at = key ? keys.indexOf(key) : -1;
  if (at < 0) return keys[0]!;
  return keys[(at + step + keys.length) % keys.length]!;
}

/** The bus tabs: Aux, Groups, Effects, Matrix, each paged to the desk's counts. */
export type BusTab = "aux" | "group" | "fx" | "matrix";

export const BUS_TABS: { id: BusTab; label: string }[] = [
  { id: "aux", label: "Aux" },
  { id: "group", label: "Groups" },
  { id: "fx", label: "Effects" },
  { id: "matrix", label: "Matrix" },
];

/** Bus strips a page shows in the bus section (the design's six beside the two masters). */
export const BUS_PAGE = 6;

/** A tab's buses, and how many pages they make. */
export function busPage(
  d: Pick<DeskView, "aux" | "groups" | "fx" | "matrix">,
  tab: BusTab,
  page: number,
  per = BUS_PAGE,
): { buses: BusView[]; pages: number; page: number; first: number; last: number; total: number } {
  const all = tab === "aux" ? d.aux : tab === "group" ? d.groups : tab === "fx" ? d.fx : d.matrix;
  const pages = Math.max(1, Math.ceil(all.length / per));
  const p = Math.min(Math.max(0, page), pages - 1);
  const buses = all.slice(p * per, (p + 1) * per);
  return { buses, pages, page: p, first: p * per + 1, last: p * per + buses.length, total: all.length };
}

/** The short code a bus strip shows (A1, G3, FX2, M1, LR, ST). */
export function busCode(kind: BusKind, index: number): string {
  switch (kind) {
    case "aux":
      return `A${index}`;
    case "group":
      return `G${index}`;
    case "fx":
      return `FX${index}`;
    case "matrix":
      return `M${index}`;
    case "main":
      return "LR";
    case "stream":
      return "ST";
    case "headphones":
      return "PH";
  }
}

/** Where a bus goes in a few letters: the desk outputs it is patched to ("3–4", "7", "1+"), or "—". */
export function busDest(outputs: readonly number[]): { code: string; tip: string } {
  if (!outputs.length) return { code: "—", tip: "Not patched to an output" };
  const sorted = [...outputs].sort((a, b) => a - b);
  const first = sorted[0]!;
  const last = sorted[sorted.length - 1]!;
  const contiguous = last - first + 1 === sorted.length;
  const code = sorted.length === 1 ? String(first) : contiguous ? `${first}–${last}` : `${first}+`;
  return { code, tip: `Desk outputs ${sorted.join(", ")}` };
}

/** A new snapshot's name: "Snapshot N", the first N not taken. */
export function newSnapshotName(names: readonly string[]): string {
  let n = names.length + 1;
  while (names.includes(`Snapshot ${n}`)) n++;
  return `Snapshot ${n}`;
}

/** A copy's name: "<name> copy", then "<name> copy 2", …; the name shortened so the copy's
 * stays within the desk's longest name (`max` characters). */
export function copyName(name: string, names: readonly string[], max = 64): string {
  const fit = (suffix: string) => {
    const room = Math.max(0, max - [...suffix].length);
    const base = [...name].length > room ? [...name].slice(0, room).join("").trimEnd() : name;
    return `${base}${suffix}`;
  };
  let c = fit(" copy");
  let n = 2;
  while (names.includes(c)) c = fit(` copy ${n++}`);
  return c;
}

/** The pan bar's words: "centre", "L 3", "R 10" (steps of 5 % from the middle). */
export function panText(pan: number): { short: string; long: string } {
  const p = Math.round(pan * 50);
  if (p === 0) return { short: "C", long: "centre" };
  const steps = Math.max(1, Math.round(Math.abs(p) / 5));
  return p < 0 ? { short: `L${steps}`, long: `left ${steps}` } : { short: `R${steps}`, long: `right ${steps}` };
}

/** A pan nudged by a key (±5 %, i.e. one step), clamped to −1 … +1. */
export const nudgePan = (pan: number, dir: number) => Math.max(-1, Math.min(1, Math.round((pan + dir * 0.1) * 100) / 100));
