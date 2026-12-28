// Screens ▸ Displays: display power (lane D10, docs/MOSAIC-DISPLAY-PLAN.md §9): the pure logic,
// unit tested. A screen's power in words, a weekly schedule in words and as rows to edit (days,
// a time, on or off), and the boxes a schedule can be set for (Vesper Mosaic Display boxes).

import type { MosaicBox, MosaicPower, MosaicPowerEvent, MosaicPowerNext, MosaicScreenPower, MosaicState, MosaicTv, MosaicTvAsk, MosaicTvPower, PostMosaicTv, SiteRole } from "$protocol";
import type { Status } from "@vesper/ui";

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

// ---- HDMI-CEC: a screen's TV (lane screens) --------------------------------------------------

/** Said under the TV controls: nothing here has been tried on a real TV yet. */
export const TV_HELP = "HDMI-CEC needs a Linux box with a CEC adapter (a graphics card's own or a USB one). It hasn't been tried on a real TV yet.";

/** The HDMI-CEC setting's choices for a screen: off, auto, and the box's devices (the one set
 * kept even when the box no longer lists it). */
export function cecChoices(p: MosaicScreenPower): { value: string; label: string }[] {
  const devices = [...(p.cecDevices ?? [])];
  if (p.cecSet && !devices.includes(p.cecSet)) devices.push(p.cecSet);
  return [
    { value: "off", label: "Off (DPMS only)" },
    { value: "auto", label: "Auto (the adapter on its connector)" },
    ...devices.map((d) => ({ value: d, label: d })),
  ];
}

/** The screen's HDMI-CEC setting as the server sends it back: `off`, `auto` or a device. */
export function cecValue(p: MosaicScreenPower): string {
  return !p.cec ? "off" : (p.cecSet ?? "auto");
}

/** Whether the screen's HDMI-CEC list can't be changed here: the server takes it from the site's
 *  admins only (`role`: this window's, as the site's status says), and a box with no HDMI-CEC
 *  device has nothing to choose. */
export function cecLocked(p: MosaicScreenPower, role: SiteRole | null | undefined): boolean {
  return role !== "admin" || (!p.cecPresent && !p.cec && !p.cecDevices?.length);
}

/** Whether the TV buttons can be used, and if not, one plain line why (`hidden`: the box can't
 * control TVs at all, or doesn't switch displays). */
export function tvControls(box: Pick<MosaicBox, "capabilities" | "power">, p: MosaicScreenPower | null | undefined): { hidden: boolean; enabled: boolean; why: string | null } {
  if (!box.power || !p) return { hidden: true, enabled: false, why: null };
  if (!box.capabilities?.includes("tv")) return { hidden: false, enabled: false, why: "This box's version can't control TVs: update it." };
  if (!p.cecPresent && !p.cecDevices?.length && !p.cecSet)
    return { hidden: false, enabled: false, why: "No HDMI-CEC adapter on this box, so its TVs can't be controlled (Windows boxes have none)." };
  if (!p.cec) return { hidden: false, enabled: false, why: "HDMI-CEC is off for this screen: an admin sets it to Auto or a device." };
  if (!p.cecPresent) return { hidden: false, enabled: false, why: "No HDMI-CEC device reaches this screen: an admin chooses one." };
  return { hidden: false, enabled: true, why: null };
}

const TV_WORDS: Record<MosaicTvPower, string> = { on: "On", standby: "Standby", turningOn: "Turning on", turningOff: "Turning off" };
const ASK_WORDS: Record<MosaicTvAsk, string> = { on: "turn on", standby: "go to standby", input: "switch to this input" };

/** The TV's power as a status dot. */
export function tvStatus(tv: MosaicTv | null | undefined): { status: Status; label: string; title?: string } {
  if (!tv) return { status: "off", label: "Not asked yet" };
  if (!tv.power) return { status: "warn", label: "No answer", title: tv.error ?? undefined };
  const status: Status = tv.power === "on" ? "ok" : tv.power === "standby" ? "off" : "warn";
  return { status, label: TV_WORDS[tv.power] };
}

/** Whether the TV's volume buttons (Vol −, Vol +, Mute) can be used: as the TV's power buttons,
 * the box's version presses volume keys (`tvVolume`), and the TV doesn't say it is in standby or
 * turning off (it takes no keys then); `why` only for what the TV row doesn't already say. */
export function tvVolumeControls(box: Pick<MosaicBox, "capabilities" | "power">, p: MosaicScreenPower | null | undefined): { enabled: boolean; why: string | null } {
  const tv = tvControls(box, p);
  if (!tv.enabled) return { enabled: false, why: null };
  if (!box.capabilities?.includes("tvVolume")) return { enabled: false, why: "This box's version can't change TV volume: update it." };
  if (p?.tv?.power === "standby") return { enabled: false, why: "The TV is off (standby): turn it on first." };
  if (p?.tv?.power === "turningOff") return { enabled: false, why: "The TV is turning off." };
  return { enabled: true, why: null };
}

/** The most volume key presses one TV ask takes (`steps`; the protocol's `TV_STEPS_MOST`). */
export const TV_STEPS_MOST = 20;

/** The TV ask for Vol + / Vol − presses that add up to `net` (up positive), at most
 * {@link TV_STEPS_MOST} presses; `null`: they cancel out. */
export function tvVolumeAsk(net: number): PostMosaicTv | null {
  if (net === 0) return null;
  const volume = net > 0 ? "up" : "down";
  const steps = Math.min(Math.abs(net), TV_STEPS_MOST);
  return steps === 1 ? { volume } : { volume, steps };
}

/** Presses (+1 / −1) sent one ask at a time: the first goes at once; those made while an ask is on
 * its way go together in one next ask (their sum). `busy` says when asks start and stop being on
 * their way. */
export function pressMerger(send: (net: number) => Promise<unknown>, busy: (on: boolean) => void): (step: 1 | -1) => Promise<void> {
  let pending = 0;
  let sending = false;
  return async (step) => {
    pending += step;
    if (sending) return;
    sending = true;
    busy(true);
    try {
      while (pending !== 0) {
        const net = pending;
        pending = 0;
        await send(net);
      }
    } catch {
      pending = 0;
    } finally {
      sending = false;
      busy(false);
    }
  };
}

/** The TV's sound in words, as it says it: "Volume 35", "Muted", or that it doesn't say (many TVs
 * don't, or only while their own speakers play). `null`: nothing to say (not asked yet, or it
 * didn't answer at all). */
export function tvSoundText(tv: MosaicTv | null | undefined): string | null {
  if (!tv?.power) return null;
  if (tv.muted) return "Muted";
  if (tv.volume != null) return `Volume ${tv.volume}`;
  if (tv.muted === false) return "Not muted · this TV doesn't report its volume";
  return "This TV doesn't report its volume";
}

/** What a TV ask is doing, for the error line when it is refused ("Turning the TV's volume up:
 * …"). */
export function tvAskWords(body: PostMosaicTv): string {
  if (body.input) return "Switching the TV to this input";
  if (body.power === "standby") return "Turning the TV off (standby)";
  if (body.power === "on") return "Turning the TV on";
  if (body.volume) return body.volume === "up" ? "Turning the TV's volume up" : "Turning the TV's volume down";
  if (body.mute === "toggle") return "Muting or unmuting the TV";
  if (body.mute !== undefined) return body.mute ? "Muting the TV" : "Unmuting the TV";
  return "Asking the TV";
}

/** "3 min ago" of a Unix time, against `now` (Unix seconds). */
export function agoText(at: number, now: number): string {
  const s = Math.max(0, Math.round(now - at));
  if (s < 60) return s <= 5 ? "just now" : `${s} s ago`;
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}

/** What happened to the TV lately, in words (its `tv` and `tv_asked` events): "Asked to switch
 * to this input just now · was Standby, changed 2 min ago". Empty: nothing yet. */
export function tvNote(tv: MosaicTv | null | undefined, now: number): string {
  if (!tv) return "";
  const parts: string[] = [];
  if (tv.asked && tv.askedAt != null) parts.push(`Asked to ${ASK_WORDS[tv.asked]} ${agoText(tv.askedAt, now)}`);
  if (tv.was && tv.changedAt != null) parts.push(`was ${TV_WORDS[tv.was]}, changed ${agoText(tv.changedAt, now)}`);
  return parts.join(" · ");
}
