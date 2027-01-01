// What is wrong on a machine, in plain words (plain TypeScript, unit tested): its list under
// a device's panel in Devices (`MachineProblems`), the count on its row and Overview's "Needs attention".
// A Vesper server says it itself (`MachineFaults`; the devices list has its counts); of any other
// device the site knows what its IDN Node reported (`SiteDevice.problems`).

import type { FaultCounts, FaultLevel, MachineFaults, ProgramRestarts, SiteDevice } from "$protocol";
import type { Status } from "@vesper/ui";
import { formatWhen } from "./logic";
import type { Machine } from "./machines";

/** How often a machine's open list is read again (ms). */
export const FAULTS_POLL_MS = 15_000;

export interface Problem {
  level: FaultLevel;
  text: string;
  /** Which program, and since when, when that is known. */
  program?: string;
  since?: string;
}

export const LEVEL_STATUS: Record<FaultLevel, Status> = { error: "error", warning: "warn", info: "info" };
const RANK: Record<FaultLevel, number> = { error: 0, warning: 1, info: 2 };

/** The machine is there to have problems: one that is off or removed is told so instead. */
export const isAway = (d: Pick<SiteDevice, "health">) => d.health === "offline" || d.health === "removed";

/** What the site itself knows is wrong with a device, errors first. */
export function deviceProblems(d: Pick<SiteDevice, "problems">): Problem[] {
  return d.problems
    .flatMap((p): Problem[] => (p.level === "ok" ? [] : [{ level: p.level, text: p.text }]))
    .sort((a, b) => RANK[a.level] - RANK[b.level]);
}

/** How many errors and warnings a machine has now. */
export function faultCounts(d: SiteDevice | null): FaultCounts {
  if (!d || isAway(d)) return { errors: 0, warnings: 0 };
  if (d.faults) return d.faults;
  const of = (l: FaultLevel) => d.problems.filter((p) => p.level === l).length;
  return { errors: of("error"), warnings: of("warning") };
}

/** "2 errors, 1 warning". */
export function countsText(c: FaultCounts): string {
  const say = (n: number, what: string) => (n ? [`${n} ${what}${n === 1 ? "" : "s"}`] : []);
  return [...say(c.errors, "error"), ...say(c.warnings, "warning")].join(", ");
}

/** The machines something doesn't work on (warnings alone don't count). */
export function brokenMachines(list: Machine[]): { key: string; name: string; problems: number }[] {
  return list.flatMap((m) => {
    const c = faultCounts(m.device);
    return c.errors ? [{ key: m.key, name: m.name, problems: c.errors + c.warnings }] : [];
  });
}

/** "Sound desk · since Today 10:42" (empty: nothing is known). */
export function problemMeta(p: Problem, now = Date.now()): string {
  return [p.program, p.since ? `since ${formatWhen(p.since, now)}` : null].filter(Boolean).join(" · ");
}

/** "Sound desk: crashed 3 times in the last hour, last at 10:42". */
export function restartText(p: ProgramRestarts): string {
  const over = p.windowSecs === 3600 ? "hour" : `${Math.round(p.windowSecs / 60)} minutes`;
  const t = Date.parse(p.lastCrash?.at ?? "");
  const at = Number.isNaN(t) ? null : `at ${new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  if (p.crashes === 1) return `${p.name}: crashed once in the last ${over}${at ? `, ${at}` : ""}`;
  return `${p.name}: crashed ${p.crashes} times in the last ${over}${at ? `, last ${at}` : ""}`;
}

export interface ProblemsView {
  list: Problem[];
  restarted: MachineFaults["programs"];
  /** What the site knows besides: lines a server's own list doesn't have. */
  also: string[];
  /** Why there is no list, or not all of it. */
  note: string | null;
}

/** What to show of a machine: `said`: what it answered; `refused`: the status of its last
 *  refusal (0: none), with its text. Null: it was asked and hasn't answered yet. */
export function problemsView(name: string, device: SiteDevice | null, server: boolean, said: MachineFaults | null, refused: { status: number; text: string } | null): ProblemsView | null {
  const only = (list: Problem[], note: string | null): ProblemsView => ({ list, restarted: [], also: [], note });
  if (device && isAway(device)) return only([], `${name} is offline, so what is wrong there can't be read.`);
  const known = device ? deviceProblems(device) : [];
  // (404: the site lists something else of that machine, not its Vesper server.)
  if (!server || refused?.status === 404) return only(known, null);
  if (refused?.status === 501) return only(known, `${name} runs an older Vesper that can't say what is wrong. Update it to see everything here.`);
  if (refused?.status === 503) return only(known, `${name} can't be reached right now, so what is wrong there can't be read.`);
  if (refused) return only(known, `Couldn't read what is wrong on ${name}: ${refused.text}`);
  if (!said) return null;
  const has = new Set(said.faults.map((f) => f.text));
  return { list: said.faults, restarted: said.programs, also: known.map((p) => p.text).filter((t) => !has.has(t)), note: null };
}
