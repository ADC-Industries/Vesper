// What the plugins cost: each one's share of the time the desk has for a block of sound, from
// the desk's state (`plugins.strips`, `plugins_load_pct`). Pure (unit tested). The figures
// change without the desk's version moving, so whoever shows them reads the state again now
// and then (`session.reread`).

import { stripText } from "../alerts/alerts";
import type { DeskView } from "./desk";
import type { PluginStrip } from "./fx";

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const obj = (v: unknown): Obj => (isObj(v) ? v : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** From this share of a block on, one plugin is a heavy one (its mean). */
export const HEAVY_PCT = 30;

/** How often the figures are read again while they show, ms. */
export const LOAD_POLL_MS = 2000;

/** One plugin's cost, in % of the time for a block. */
export interface PluginLoad {
  /** The strip as the desk names it ("channel 13", "fx 1"). */
  strip: string;
  /** Its place in the strip's chain, from 0. */
  index: number;
  name: string;
  pct: number;
  /** The worst block of the last 10–20 s; null when the desk doesn't say. */
  worstPct: number | null;
  /** How many blocks it alone took too much of (over half, unless the desk is set otherwise),
   *  since the strip's plugins were loaded. */
  over: number;
  heavy: boolean;
}

/** `plugins.strips` as (strip, entry) pairs: a list of entries naming their strip, or an object
 *  by strip. */
function strips(desk: unknown): [string, Obj][] {
  const s = obj(obj(desk).plugins).strips;
  if (isObj(s)) return Object.entries(s).map(([k, v]) => [k, Array.isArray(v) ? { plugins: v } : obj(v)]);
  return arr(s).map((e) => [str(obj(e).strip), obj(e)]);
}

/** Every plugin the desk gives a cost for. */
export function pluginLoads(desk: unknown): PluginLoad[] {
  const block = num(obj(desk).block);
  const rate = num(obj(desk).rate);
  if (!block || !rate) return [];
  const pct = (us: number) => (us / ((block / rate) * 1e6)) * 100;
  return strips(desk).flatMap(([strip, e]) =>
    arr(e.plugins).flatMap((raw, i): PluginLoad[] => {
      const p = obj(raw);
      const mean = num(p.block_us);
      if (!strip || mean === null) return [];
      const worst = num(p.block_worst_us);
      const share = pct(mean);
      return [
        {
          strip,
          index: num(p.index) ?? i,
          name: str(p.name) || str(p.key) || `Plugin ${i + 1}`,
          pct: share,
          worstPct: worst === null ? null : pct(worst),
          over: num(p.over_share) ?? 0,
          heavy: share >= HEAVY_PCT,
        },
      ];
    }),
  );
}

/** The cost of the plugin at `index` of a strip's chain; undefined when the desk gives none. */
export function loadOf(loads: readonly PluginLoad[], strip: PluginStrip, index: number): PluginLoad | undefined {
  const name = "channel" in strip ? `channel ${strip.channel}` : `fx ${strip.fx}`;
  return loads.find((l) => l.strip === name && l.index === index);
}

/** The heaviest plugins that take any time (bypassed or asleep ones take none), heaviest first, by the strip's name as people know it. */
export function heaviest(loads: readonly PluginLoad[], view: DeskView | null, most = 5): (PluginLoad & { where: string })[] {
  return loads
    .filter((l) => l.pct > 0)
    .sort((a, b) => b.pct - a.pct)
    .slice(0, most)
    .map((l) => {
      const where = stripText(l.strip, view);
      return { ...l, where: where[0] ? where[0].toUpperCase() + where.slice(1) : where };
    });
}

/** All plugins together, in % of the time for a block; null without plugins. */
export function totalLoad(desk: unknown): number | null {
  return num(obj(desk).plugins_load_pct);
}

/** `12%`, `0.4%`, `under 0.1%`. */
export function pctText(pct: number): string {
  if (pct >= 10) return `${Math.round(pct)}%`;
  const t = Math.round(pct * 10) / 10;
  return pct > 0 && t === 0 ? "under 0.1%" : `${t}%`;
}

/** A plugin's cost in full (the tooltip). */
export function loadTitle(l: PluginLoad): string {
  const parts = [`Takes ${pctText(l.pct)} of the time the desk has for each block of sound`];
  if (l.worstPct !== null) parts.push(`up to ${pctText(l.worstPct)} in the last seconds`);
  if (l.over > 0) parts.push(`too much ${l.over === 1 ? "once" : `${l.over} times`}`);
  return `${parts.join(", ")}.`;
}
