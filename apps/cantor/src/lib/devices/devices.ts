// Phones (the musicians' phones: IDN Voice talkback and the in-ear mixes), its decisions pure
// (unit tested): the device lists, the expiry date, which send changes ask first, the in-ear
// mixes and their levels read from the desk's state, who listens to which mix.
//
// The server's side: `/api/v1/cantor/voice…` (protocol README, "Cantor ▸ Phones"); the desk's
// in-ear mixes are the engine's own (`settings.iem_mixes`, `iem.mixes[].who`), changed with
// `iem_mix` like any desk command.

import type { CantorCommand, CantorVoice, CantorVoiceDevice, CantorVoiceLatency, CantorVoiceSends } from "$protocol";

/** The talkback channel's latency modes (admins choose). */
export const LATENCIES: { value: CantorVoiceLatency; label: string; title: string }[] = [
  { value: "standard", label: "Standard", title: "20 ms frames, sent reliably: works on every network" },
  { value: "low", label: "Low", title: "10 ms frames and a shorter buffer, still sent reliably" },
  { value: "datagram", label: "Lowest", title: "As Low, sent without resending: a lost packet is a gap, never a delay" },
];

/** The devices in use (paired or waiting for their code), and the archived ones. */
export function deviceLists(v: CantorVoice | null | undefined): { live: CantorVoiceDevice[]; archived: CantorVoiceDevice[] } {
  const all = v?.devices ?? [];
  const byName = (a: CantorVoiceDevice, b: CantorVoiceDevice) => a.name.localeCompare(b.name) || a.createdMs - b.createdMs;
  return {
    live: all.filter((d) => d.state !== "archived").sort(byName),
    archived: all.filter((d) => d.state === "archived").sort(byName),
  };
}

/** A date input's value (`YYYY-MM-DD`, local) for `ms`; "" for none. */
export function dateValue(ms: number | null | undefined): string {
  if (!ms) return "";
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** The expiry for a date input's value: the end of that day, local (null for ""; undefined
 *  for a date that isn't one). */
export function expiryOf(value: string): number | null | undefined {
  if (!value) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return undefined;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 23, 59, 59);
  return Number.isNaN(d.getTime()) ? undefined : d.getTime();
}

/** A device's state in words for its row. */
export function deviceStatus(d: CantorVoiceDevice, now = Date.now()): string {
  if (d.state === "pending") {
    if (d.codeExpiresMs && d.codeExpiresMs < now) return "Its pairing code ran out: make a new one";
    return "Waiting for the phone to enter its pairing code";
  }
  if (d.state === "archived") return "Archived: off, kept here";
  if (d.muted) return "Muted: its talk is off";
  if (d.talking) return "Talking";
  return "Paired";
}

/** How an archived phone comes back: on again with the sign-in it had (it paired before), or
 *  a new pairing code (it never paired). */
export function comeBack(d: CantorVoiceDevice): "reactivate" | "code" {
  return d.pairedMs ? "reactivate" : "code";
}

/** The send change needs the operator's yes: the main mix or the stream turned on. */
export function sendsNeedConfirm(was: CantorVoiceSends, next: CantorVoiceSends): boolean {
  return (next.main && !was.main) || (next.stream && !was.stream);
}

/** The warning shown before that yes. */
export function sendsWarning(next: CantorVoiceSends, was: CantorVoiceSends): string {
  const places = [next.main && !was.main ? "the main mix (the PA)" : null, next.stream && !was.stream ? "the stream" : null].filter(Boolean);
  return `Everything the musicians say on their phones will be heard in ${places.join(" and ")}. Talkback is usually only for the band and the sound desk.`;
}

/** The aux bus list with `n` turned on or off (sorted). */
export function toggleAux(aux: readonly number[], n: number, on: boolean): number[] {
  const s = new Set(aux);
  if (on) s.add(n);
  else s.delete(n);
  return [...s].sort((a, b) => a - b);
}

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, d: number): number => (typeof v === "number" && Number.isFinite(v) ? v : d);

/** One channel's place in an in-ear mix. */
export interface MixChannel {
  /** The desk channel (from 1). */
  n: number;
  name: string;
  /** In the mix (listed). */
  on: boolean;
  levelDb: number;
  pan: number;
  mute: boolean;
}

/** An in-ear mix: its channels (those marked for the in-ears), who listens to it now. */
export interface IemMix {
  id: string;
  name: string;
  masterDb: number;
  channels: MixChannel[];
  /** The listeners' site names (`phone:<id>` for a paired phone). */
  who: { name: string; user: string }[];
}

/** The desk's in-ear mixes, from its state (`settings.iem_mixes`, `settings.channels[].iem`,
 *  `iem.mixes[].who`); `skip`: channels not to show (the engineer's talkback microphone). */
export function iemMixes(desk: unknown, skip: readonly number[] = []): IemMix[] {
  const d = obj(desk);
  const s = obj(d.settings);
  const chans = arr(s.channels).map(obj);
  const marked = chans.map((c, i) => ({ n: i + 1, name: typeof c.name === "string" && c.name ? c.name : `Ch ${i + 1}`, iem: c.iem === true })).filter((c) => c.iem && !skip.includes(c.n));
  const who = new Map<string, { name: string; user: string }[]>();
  for (const m of arr(obj(d.iem).mixes).map(obj)) {
    if (typeof m.id === "string") who.set(m.id, arr(m.who).map(obj).map((w) => ({ name: String(w.name ?? w.user ?? ""), user: String(w.user ?? "") })));
  }
  return arr(s.iem_mixes)
    .map(obj)
    .filter((m) => typeof m.id === "string")
    .map((m) => {
      const listed = obj(m.channels);
      return {
        id: m.id as string,
        name: typeof m.name === "string" && m.name ? m.name : (m.id as string),
        masterDb: num(m.master_db, 0),
        channels: marked.map((c) => {
          const e = listed[String(c.n)];
          const o = obj(e);
          return { n: c.n, name: c.name, on: e !== undefined && e !== null, levelDb: num(o.level_db, 0), pan: num(o.pan, 0), mute: o.mute === true };
        }),
        who: who.get(m.id as string) ?? [],
      };
    });
}

/** `iem_mix` for one channel of a mix (`entry` null: out of the mix). */
export function mixChannelCmd(mix: string, n: number, entry: { levelDb?: number; mute?: boolean; pan?: number } | null): CantorCommand {
  if (entry === null) return { cmd: "iem_mix", body: { id: mix, channels: { [String(n)]: null } } };
  const e: Obj = {};
  if (entry.levelDb !== undefined) e.level_db = Math.max(-90, Math.min(10, Math.round(entry.levelDb * 10) / 10));
  if (entry.mute !== undefined) e.mute = entry.mute;
  if (entry.pan !== undefined) e.pan = Math.max(-1, Math.min(1, entry.pan));
  return { cmd: "iem_mix", body: { id: mix, channels: { [String(n)]: e } } };
}

/** The engineer's talkback microphone channel (the desk's `settings.talkback.channel`; 0 none). */
export function talkMicChannel(desk: unknown): number {
  return num(obj(obj(obj(desk).settings).talkback).channel, 0);
}

/** The mix's name a device listens to now ("" none). */
export function listeningName(d: CantorVoiceDevice, mixes: readonly IemMix[]): string {
  if (!d.listening) return "";
  return mixes.find((m) => m.id === d.listening)?.name ?? d.listening;
}

/** A device's allowed mixes with `mix` ticked or not (in the desk's order). */
export function toggleMix(allowed: readonly string[], mix: string, on: boolean, order: readonly IemMix[]): string[] {
  const s = new Set(allowed);
  if (on) s.add(mix);
  else s.delete(mix);
  const ids = order.map((m) => m.id);
  return [...s].sort((a, b) => (ids.indexOf(a) + 1 || 999) - (ids.indexOf(b) + 1 || 999));
}

/** A level in dB for the mix table ("−∞" at the bottom). */
export function dbText(db: number): string {
  if (db <= -90) return "−∞";
  const r = Math.round(db * 10) / 10;
  return `${r > 0 ? "+" : r < 0 ? "−" : ""}${Math.abs(r).toFixed(1)}`;
}

/** What [`coalesce`] gives: `kick` asks for a run, `stop` drops one put off. */
export interface Coalesced {
  kick(): void;
  stop(): void;
}

/**
 * Runs `run` at most once every `gapMs`: the first kick runs it at once, kicks within the gap
 * after a run are put off to the gap's end and run it once together (the Phones page reloads
 * on the desk's events, which come in bursts).
 */
export function coalesce(run: () => void, gapMs: number): Coalesced {
  let last = -Infinity;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const fire = () => {
    timer = null;
    last = Date.now();
    run();
  };
  return {
    kick() {
      if (timer) return;
      const wait = last + gapMs - Date.now();
      if (wait <= 0) fire();
      else timer = setTimeout(fire, wait);
    },
    stop() {
      if (timer) clearTimeout(timer);
      timer = null;
    },
  };
}
