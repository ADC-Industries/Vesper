// What is wrong on a machine, in plain words (plain TypeScript, unit tested): its list under
// a device's panel in Devices (`MachineProblems`), the count on its row and Overview's "Needs attention".
// A Vesper server says it itself (`MachineFaults`; the devices list has its counts); of any other
// device the site knows what its IDN Node reported (`SiteDevice.problems`).

// What somebody acknowledged (`acked`: the keys) is left out of every count and dot.

import type { FaultCounts, FaultLevel, LauncherEntry, MachineFaults, ProgramRestarts, SiteDevice } from "$protocol";
import type { Status } from "@vesper/ui";
import { NONE_ACKED, faultKey, isOpen, launcherAlerts, offlineKey, problemKey, type Acked, type Alert } from "@vesper/client/site";
import { formatWhen } from "./logic";
import type { Machine } from "./machines";

/** How often a machine's open list is read again (ms). */
export const FAULTS_POLL_MS = 15_000;

export interface Problem extends Alert {
  level: FaultLevel;
  /** Which program, and since when, when that is known. */
  program?: string;
  since?: string;
}

export const LEVEL_STATUS: Record<FaultLevel, Status> = { error: "error", warning: "warn", info: "info" };
const RANK: Record<FaultLevel, number> = { error: 0, warning: 1, info: 2 };

/** The machine is there to have problems: one that is off or removed is told so instead. */
export const isAway = (d: Pick<SiteDevice, "health">) => d.health === "offline" || d.health === "removed";

/** What the site itself knows is wrong with a device, errors first. */
export function deviceProblems(d: Pick<SiteDevice, "fingerprint" | "problems">): Problem[] {
  return worstFirst(d.problems.flatMap((p): Problem[] => (p.level === "ok" ? [] : [{ key: problemKey(d.fingerprint, p), level: p.level, text: p.text }])));
}
const worstFirst = (list: Problem[]) => list.sort((a, b) => RANK[a.level] - RANK[b.level]);

/** What a Vesper server said (`server`: its fingerprint; null: the one connected to has none). */
export const serverProblems = (server: string | null, said: MachineFaults): Problem[] =>
  said.faults.map(({ key, level, text, program, since }) => ({ key: faultKey(server, { key }), level, text, program, since }));

/** A device that is out of reach. */
export const offlineAlert = (d: Pick<SiteDevice, "fingerprint" | "lastSeen">): Problem => ({ key: offlineKey(d.fingerprint, d.lastSeen), level: "error", text: "It is offline.", since: d.lastSeen });

/** What its Launcher says is wrong with its programs. */
export const programProblems = (l: LauncherEntry | null): Problem[] => (l ? launcherAlerts(l).map(({ key, text, program, since }) => ({ key, level: "warning", text, program, since })) : []);

/** How many errors and warnings a device has now (a Vesper server's own counts come without what
 *  is acknowledged). */
export function faultCounts(d: SiteDevice | null, acked: Acked = NONE_ACKED): FaultCounts {
  if (!d || isAway(d)) return { errors: 0, warnings: 0 };
  return d.faults ?? count(deviceProblems(d), acked);
}
function count(list: Problem[], acked: Acked): FaultCounts {
  const of = (l: FaultLevel) => list.filter((p) => p.level === l && isOpen(p, acked)).length;
  return { errors: of("error"), warnings: of("warning") };
}

/** The same for a machine, with its programs as its Launcher reports them. */
export function machineCounts(m: Pick<Machine, "device" | "launcher">, acked: Acked = NONE_ACKED): FaultCounts {
  const d = faultCounts(m.device, acked);
  const l = count(programProblems(m.launcher), acked);
  return { errors: d.errors + l.errors, warnings: d.warnings + l.warnings };
}

/** What a line about several alerts acknowledges: those known, and everything wrong on these
 *  servers, which are asked first (the devices list has only their counts). */
export interface Covered {
  alerts: Alert[];
  servers: { fingerprint: string; name: string }[];
}

/** Everything wrong on these machines that nobody acknowledged. */
export function covered(list: Machine[], acked: Acked): Covered {
  const known = (m: Machine): Problem[] => {
    const d = m.device;
    const device = !d ? [] : isAway(d) ? [offlineAlert(d)] : deviceProblems(d);
    return [...device, ...programProblems(m.launcher)];
  };
  return {
    alerts: list.flatMap((m) => known(m).filter((p) => isOpen(p, acked)).map((p) => ({ key: p.key, text: p.text, machine: m.name }))),
    servers: list.flatMap(({ device: d, name }) => (d && !isAway(d) && d.faults && d.faults.errors + d.faults.warnings ? [{ fingerprint: d.fingerprint, name }] : [])),
  };
}

/** "2 errors, 1 warning". */
export function countsText(c: FaultCounts): string {
  const say = (n: number, what: string) => (n ? [`${n} ${what}${n === 1 ? "" : "s"}`] : []);
  return [...say(c.errors, "error"), ...say(c.warnings, "warning")].join(", ");
}

/** The machines something doesn't work on (warnings alone don't count). */
export function brokenMachines(list: Machine[], acked: Acked = NONE_ACKED): { key: string; name: string; problems: number }[] {
  return list.flatMap((m) => {
    const c = machineCounts(m, acked);
    return c.errors ? [{ key: m.key, name: m.name, problems: c.errors + c.warnings }] : [];
  });
}

/** "Sound desk · since Today 10:42" (empty: nothing is known). */
export function problemMeta(p: Pick<Problem, "program" | "since">, now = Date.now()): string {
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
  /** Everything known, acknowledged or not, errors first. */
  list: Problem[];
  restarted: MachineFaults["programs"];
  /** Why there is no list, or not all of it. */
  note: string | null;
}

/** The machine whose problems are shown. */
export interface ProblemsOf {
  name: string;
  device: SiteDevice | null;
  launcher: LauncherEntry | null;
  /** It is a Vesper server, which is asked itself (`fingerprint`; null: the one connected to,
   *  without one). */
  server: boolean;
  fingerprint: string | null;
}

/** What to show of a machine: `said`: what it answered; `refused`: the status of its last
 *  refusal (0: none), with its text. Null: it was asked and hasn't answered yet. */
export function problemsView({ name, device, launcher, server, fingerprint }: ProblemsOf, said: MachineFaults | null, refused: { status: number; text: string } | null): ProblemsView | null {
  const programs = programProblems(launcher);
  const only = (list: Problem[], note: string | null): ProblemsView => ({ list: worstFirst([...list, ...programs]), restarted: [], note });
  if (device && isAway(device)) return only(device.health === "offline" ? [offlineAlert(device)] : [], `${name} is offline, so what is wrong there can't be read.`);
  const known = device ? deviceProblems(device) : [];
  // (404: the site lists something else of that machine, not its Vesper server.)
  if (!server || refused?.status === 404) return only(known, null);
  if (refused?.status === 501) return only(known, `${name} runs an older Vesper that can't say what is wrong. Update it to see everything here.`);
  if (refused?.status === 503) return only(known, `${name} can't be reached right now, so what is wrong there can't be read.`);
  if (refused) return only(known, `Couldn't read what is wrong on ${name}: ${refused.text}`);
  if (!said) return null;
  // (What the site knows of it too is one problem: acknowledged for both.)
  const faults = serverProblems(fingerprint, said).map((f) => {
    const also = known.filter((p) => p.text === f.text).map((p) => p.key);
    return also.length ? { ...f, also } : f;
  });
  const has = new Set(said.faults.map((f) => f.text));
  return { ...only([...faults, ...known.filter((p) => !has.has(p.text))], null), restarted: said.programs };
}
