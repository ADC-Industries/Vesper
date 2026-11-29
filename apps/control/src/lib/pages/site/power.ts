// Site ▸ Displays: display power (lane D10, docs/MOSAIC-DISPLAY-PLAN.md §9): the pure logic,
// unit tested. A screen's power in words, a weekly schedule in words and as rows to edit (days,
// a time, on or off), and the boxes a schedule can be set for (Vesper Mosaic Display boxes).

import type { MosaicBox, MosaicPower, MosaicPowerEvent, MosaicPowerNext, MosaicScreenPower, MosaicState } from "$protocol";
import type { Status } from "../../ui/types";

/** Monday = 0 … Sunday = 6, as the server counts. */
export const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

/** `HH:MM` of minutes after midnight. */
export function timeText(minute: number): string {
  const m = Math.max(0, Math.min(1439, Math.round(minute)));
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}

/** Minutes after midnight of `HH:MM` (`null`: not a time). */
export function parseTime(t: string): number | null {
  const m = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(t);
  if (!m) return null;
  const [h, mm] = [Number(m[1]), Number(m[2])];
  return h < 24 && mm < 60 ? h * 60 + mm : null;
}

/** Days in words: "every day", "Mon–Fri", "Sat, Sun", "Mon, Wed–Fri". */
export function daysText(days: readonly number[]): string {
  const d = [...new Set(days)].filter((x) => x >= 0 && x <= 6).sort((a, b) => a - b);
  if (d.length === 0 || d.length === 7) return "every day";
  const runs: string[] = [];
  const at = (k: number) => d[k] ?? -1;
  for (let i = 0; i < d.length; ) {
    let j = i;
    while (j + 1 < d.length && at(j + 1) === at(j) + 1) j++;
    runs.push(j - i >= 2 ? `${DAYS[at(i)]}–${DAYS[at(j)]}` : d.slice(i, j + 1).map((x) => DAYS[x]).join(", "));
    i = j + 1;
  }
  return runs.join(", ");
}

/** A schedule in words ("Always on" without one). */
export function scheduleText(events: readonly MosaicPowerEvent[] | undefined): string {
  if (!events?.length) return "Always on";
  return [...events]
    .sort((a, b) => a.minute - b.minute)
    .map((e) => `${daysText(e.days)} ${timeText(e.minute)} ${e.on ? "on" : "off"}`)
    .join(" · ");
}

/** "Mon 07:30" of an RFC 3339 time, in its own zone's wall clock (the site server's). */
export function whenText(rfc3339: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(rfc3339);
  if (!m) return rfc3339;
  const day = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]))).getUTCDay();
  return `${DAYS[(day + 6) % 7]} ${m[4]}:${m[5]}`;
}

/** The next scheduled change in words ("Off at Sun 22:00"). */
export function nextText(next: MosaicPowerNext | null | undefined): string | null {
  return next ? `${next.on ? "On" : "Off"} at ${whenText(next.at)}` : null;
}

/** A screen's power as a status dot: what the box says, and what Vesper wants when they
 * differ (a TV switched on with its remote, a box not reached). */
export function powerStatus(p: MosaicScreenPower): { status: Status; label: string; title?: string } {
  const said = p.state === "on" ? "On" : p.state === "standby" ? "Standby" : "Unknown";
  const differs = p.state !== "unknown" && (p.state === "on") !== p.on;
  const label = differs ? `${said} (wanted ${p.on ? "on" : "off"})` : said;
  const status: Status = p.problem ? "warn" : p.state === "on" ? "ok" : p.state === "standby" ? "off" : "warn";
  return { status, label, title: p.problem ?? undefined };
}

/** What holds the box's power now, in words. */
export function boxPowerNote(p: MosaicPower | null | undefined): string {
  if (!p) return "";
  if (!p.supported) return "This box's version can't switch its displays: update it.";
  const now = p.on ? "On" : "Off";
  if (p.manual) return p.manualUntil ? `${now} by hand until ${whenText(p.manualUntil)}` : `${now} by hand`;
  const next = nextText(p.next);
  return p.schedule.length ? `${now} by the schedule${next ? ` · ${next}` : ""}` : "Always on (no schedule)";
}

/** The boxes a schedule is set for: those the server reports power for. */
export function powerBoxes(state: MosaicState | null): MosaicBox[] {
  return (state?.boxes ?? []).filter((b) => b.power);
}

/** A schedule row being edited. */
export interface PowerRow {
  days: number[];
  time: string;
  on: boolean;
}

export function rowsOf(events: readonly MosaicPowerEvent[] | undefined): PowerRow[] {
  return (events ?? []).map((e) => ({ days: [...e.days], time: timeText(e.minute), on: e.on }));
}

/** The rows as a schedule, or what is wrong with them. */
export function eventsOf(rows: readonly PowerRow[]): { events: MosaicPowerEvent[]; error?: string } {
  const events: MosaicPowerEvent[] = [];
  for (const [i, r] of rows.entries()) {
    const minute = parseTime(r.time);
    if (minute === null) return { events: [], error: `Row ${i + 1}: a time as HH:MM (00:00 to 23:59)` };
    events.push({ days: [...new Set(r.days)].sort((a, b) => a - b), minute, on: r.on });
  }
  if (events.length > 64) return { events: [], error: "At most 64 changes" };
  return { events };
}

/** Toggles a day of a row (none left: every day). */
export function toggleDay(r: PowerRow, day: number): PowerRow {
  const days = r.days.includes(day) ? r.days.filter((d) => d !== day) : [...r.days, day].sort((a, b) => a - b);
  return { ...r, days };
}

/** A usual week to start from: weekdays 07:30–22:00, Sunday 06:00–13:00 (edit to taste). */
export function sampleRows(): PowerRow[] {
  return [
    { days: [0, 1, 2, 3, 4, 5], time: "07:30", on: true },
    { days: [0, 1, 2, 3, 4, 5], time: "22:00", on: false },
    { days: [6], time: "06:00", on: true },
    { days: [6], time: "13:00", on: false },
  ];
}
