// The open pack as the page shows it: what the desk says, with the musician's own changes on
// top until the desk has them. So a fader under a finger stays there whatever the desk or
// another device does meanwhile, and nothing jumps back while a change is on its way. Pure
// (unit tested).

import type { PackAsk, PackChannel, PackMeters, PackMix, PackSend, PackState } from "$protocol";

/** A change of the pack itself, or of channels in it. */
export type Change = { level?: number; mute?: boolean } | PackSend[];

interface Own {
  value: number | boolean;
  /** The message it went with; null: it hasn't gone yet. */
  seq: number | null;
}

/** What a control is called here: `level` and `mute` of the pack, `3 level` of channel 3. */
export const controlOf = (field: "level" | "mute" | "on" | "pan", n?: number): string => (n === undefined ? field : `${n} ${field}`);

export class Mixer {
  state: PackState | null = null;
  meters: PackMeters | null = null;
  private own = new Map<string, Own>();
  private held = new Set<string>();
  private seq = 0;

  /** A new connection: what was on its way is lost, the desk's word holds. */
  connected(): void {
    this.own.clear();
    this.held.clear();
    this.seq = 0;
    this.meters = null;
  }

  /** The desk's word. */
  heard(s: PackState): void {
    // (Another pack is open: the changes were the one before's.)
    if (this.state?.mix?.bus !== s.mix?.bus) {
      this.own.clear();
      this.held.clear();
      this.meters = null;
    }
    this.state = s;
    for (const [k, o] of this.own) if (o.seq !== null && o.seq <= s.done && !this.held.has(k)) this.own.delete(k);
  }

  /** A finger is on `control`: it is the musician's until `letGo`. */
  hold(control: string): void {
    this.held.add(control);
  }

  letGo(control: string): void {
    this.held.delete(control);
    const o = this.own.get(control);
    if (o && o.seq !== null && o.seq <= (this.state?.done ?? 0)) this.own.delete(control);
  }

  change(c: Change): void {
    const set = (k: string, value: number | boolean | undefined) => value !== undefined && this.own.set(k, { value, seq: null });
    if (Array.isArray(c)) for (const x of c) for (const f of ["on", "level", "pan"] as const) set(controlOf(f, x.n), x[f]);
    else for (const f of ["level", "mute"] as const) set(controlOf(f), c[f]);
  }

  /** The message with every change that hasn't gone yet; null: there is none. */
  take(): PackAsk | null {
    const mix = this.state?.mix;
    if (!mix || ![...this.own.values()].some((o) => o.seq === null)) return null;
    const ask: PackAsk = { bus: mix.bus, seq: ++this.seq, channels: [] };
    const channels = new Map<number, PackSend>();
    for (const [k, o] of this.own) {
      if (o.seq !== null) continue;
      o.seq = ask.seq;
      const [a, b] = k.split(" ") as [string, string | undefined];
      if (b === undefined) Object.assign(ask, { [a]: o.value });
      else channels.set(Number(a), { ...(channels.get(Number(a)) ?? { n: Number(a) }), [b]: o.value });
    }
    ask.channels = [...channels.values()];
    return ask;
  }

  /** The message that opens pack `bus`. */
  open(bus: number): PackAsk {
    return { bus, seq: ++this.seq, channels: [] };
  }

  /** The open pack as it is shown. */
  view(): PackMix | null {
    const mix = this.state?.mix;
    if (!mix || !this.own.size) return mix ?? null;
    const of = <T extends number | boolean | undefined>(k: string, desk: T): T => (this.own.get(k)?.value as T) ?? desk;
    const channel = (c: PackChannel): PackChannel => ({
      ...c,
      on: of(controlOf("on", c.n), c.on),
      level: of(controlOf("level", c.n), c.level),
      ...(c.pan === undefined ? {} : { pan: of(controlOf("pan", c.n), c.pan) }),
    });
    return { ...mix, level: of("level", mix.level), mute: of("mute", mix.mute), channels: mix.channels.map(channel) };
  }
}
