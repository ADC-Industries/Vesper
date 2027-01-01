// The warnings under the header, pure (unit tested): what the server's Cantor status says is
// wrong (`recordingStopped`, `restarted`, `problems`) in plain words. Alerts.svelte shows them.

import type { CantorProblem, CantorRecordingStopped, CantorRestarted, CantorStatus, CantorStoppedPart } from "$protocol";
import type { DeskView } from "../console/desk";
import { clockText, sizeText } from "../recordings/recordings";

export interface Alert {
  /** Its key in the list (and the test id, `alert-<key>`). */
  key: "stopped" | "restarted" | "node" | "saved" | "disk" | "late" | "trouble" | "plugins" | "sound";
  level: "error" | "warning";
  title: string;
  /** What it means and what to do. */
  text: string;
  /** Everything, in the desk's own words (the tooltip). */
  detail: string;
  /** Put aside with this number (`recording_stopped_dismiss`); absent: it goes by itself. */
  dismiss?: number;
}

/** Under this much free space a disk counts as full. */
const FULL = 1_000_000_000;
/** The plugins named before "and N more". */
const PLUGINS_NAMED = 3;

/** `10:42`, or with the day when that isn't today. */
export function whenText(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date(now).toDateString() ? time : `${d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}, ${time}`;
}

/** Whether the disk is the reason, and what to do about it. */
function disk(s: CantorRecordingStopped): string {
  if (s.freeBytes == null) return "The folder for recordings can't be reached: check that its disk is connected";
  if (s.freeBytes < FULL) return `The server's disk is full (${sizeText(s.freeBytes)} free): free some space`;
  return "Check the server's disk for recordings";
}

function stoppedAlert(s: CantorRecordingStopped, now: number): Alert {
  const name = s.recording ? ` “${s.recording}”` : "";
  const when = whenText(s.atMs, now);
  // The desk's figure may be about 2 seconds short.
  const kept =
    !s.started || s.keptSeconds == null ? "" : s.keptSeconds > 0 ? ` About the first ${clockText(s.keptSeconds)} was kept.` : " Little or nothing of it was kept.";
  return {
    key: "stopped",
    level: "error",
    title: s.started ? `Recording STOPPED at ${when}` : `Recording did NOT start (${when})`,
    text: `${s.started ? `The recording${name} stopped by itself.${kept}` : `The recording${name} couldn't start.`} ${disk(s)}, then press Record again.`,
    detail: `The desk says: ${s.why}`,
    dismiss: s.id,
  };
}

/** A strip as people know it: "channel 3 (Lead vocal)", from the desk's "channel 3". */
export function stripText(strip: string, desk: DeskView | null): string {
  const m = /^(channel|aux|group|matrix|fx) (\d+)$/.exec(strip);
  if (!m) return strip === "main" ? "the main mix" : strip;
  const n = Number(m[2]);
  const list = desk && { channel: desk.channels, aux: desk.aux, group: desk.groups, matrix: desk.matrix, fx: desk.fx }[m[1] as "channel"];
  const name = list?.[n - 1]?.name;
  const place = `${m[1] === "fx" ? "FX" : m[1]} ${n}`;
  return name && name.toLowerCase() !== place.toLowerCase() ? `${place} (${name})` : place;
}

/** `2 h 5 min`, `12 min`, `less than a minute` (rounded down). */
export function leftText(seconds: number): string {
  const min = Math.floor(seconds / 60);
  if (min < 1) return "less than a minute";
  const h = Math.floor(min / 60);
  return h ? `${h} h${min % 60 ? ` ${min % 60} min` : ""}` : `${min} min`;
}

const PARTS: Record<CantorStoppedPart, string> = {
  soundcheck: "The soundcheck was stopped: the stage is live.",
  player: "The track player was stopped.",
  export: "The export of a recording was stopped.",
};

function restartedAlert(r: CantorRestarted, now: number): Alert {
  const rec = r.recording;
  const recording = !rec ? [] : [rec.now ? `The recording “${rec.before}” was cut off and goes on as “${rec.now}”.` : `The recording “${rec.before}” was cut off and couldn't be started again.`];
  return {
    key: "restarted",
    level: "warning",
    title: `The desk stopped by itself and was started again at ${whenText(r.atMs, now)}`,
    text: [...recording, ...r.stopped.map((p) => PARTS[p]), "Talk and solo are off."].join(" "),
    detail: "The desk's settings are as they were. A recording that was cut off keeps all but about its last two seconds.",
    dismiss: r.id,
  };
}

type Low = Extract<CantorProblem, { kind: "diskLow" }>;

/** `rate`: the bytes a second the recording writes (null: not known). */
function diskAlert(p: Low, rate: number | null): Alert {
  const free = p.freeBytes == null ? "" : `${sizeText(p.freeBytes)} left${rate ? `, ${p.freeBytes < rate * 60 ? "" : "about "}${leftText(p.freeBytes / rate)} at this rate` : ""}. `;
  return {
    key: "disk",
    level: "warning",
    title: "The disk for recordings is almost full",
    text: `The recording “${p.recording}” will stop when it is full. ${free}Free some space on the server now.`,
    detail: "This goes away once there is room again.",
  };
}

/** What is wrong with the desk's sound, worst first, and its banner's title. */
const SOUND: [string, string][] = [
  ["sound_missing", "Sound is missing from a source"],
  ["clock_here_wrong", "The server's clock is wrong"],
  ["source_clock_wrong", "A source's clock is wrong"],
  ["plugins_late", "A channel's plugins are too slow"],
  ["realtime_refused", "The desk has no priority on this server"],
  ["clock_restarted", "The desk's clock was started again"],
];

type Sound = Extract<CantorProblem, { kind: "sound" }>;

function soundAlert(list: Sound[]): Alert {
  const rank = (p: Sound) => (SOUND.findIndex(([k]) => k === p.problem) + SOUND.length + 1) % (SOUND.length + 1);
  const sorted = [...list].sort((a, b) => rank(a) - rank(b));
  const first = sorted[0]!;
  const said = /[.!?]$/.test(first.error) ? first.error : `${first.error}.`;
  return {
    key: "sound",
    level: "warning",
    title: SOUND.find(([k]) => k === first.problem)?.[1] ?? "Something is wrong with the desk's sound",
    text: `${said.charAt(0).toUpperCase()}${said.slice(1)}${list.length > 1 ? ` And ${list.length - 1} more.` : ""}`,
    detail: sorted.map((p) => p.error).join("\n"),
  };
}

type Failed = Extract<CantorProblem, { kind: "pluginFailed" }>;

function pluginsAlert(list: Failed[], desk: DeskView | null): Alert {
  const said = (p: Failed) => {
    const what = p.plugin ? `“${p.plugin}”` : "The plugins";
    return p.strip ? `${what} on ${stripText(p.strip, desk)}` : p.plugin ? what : "The desk's plugins";
  };
  const more = list.length - PLUGINS_NAMED;
  const one = list.length === 1 && !!list[0]!.plugin;
  // One that can't be loaded takes its strip's other plugins with it, one that crashed doesn't;
  // the desk doesn't tell which it was: words that are true for both.
  const named = list.some((p) => p.plugin && p.strip);
  const without = !named
    ? `The sound goes on without ${one ? "it" : "them"}.`
    : one
      ? `${/^channel /.test(list[0]!.strip) ? "That channel" : "That bus"} plays without it, and maybe without its other plugins too.`
      : "The sound goes on there without them, and maybe without the other plugins there too.";
  return {
    key: "plugins",
    level: "warning",
    title: one ? "A plugin isn't working" : "Plugins aren't working",
    text: `${list.slice(0, PLUGINS_NAMED).map(said).join(", ")}${more > 0 ? ` and ${more} more` : ""}. ${without}`,
    detail: list.map((p) => `${said(p)}: ${p.error}`).join("\n"),
  };
}

/** The warnings now, the worst first (`rate`: the bytes a second the recording being made
 *  writes). */
export function alertsOf(status: Pick<CantorStatus, "recordingStopped" | "restarted" | "problems"> | null, desk: DeskView | null, now = Date.now(), rate: number | null = null): Alert[] {
  if (!status) return [];
  const out: Alert[] = [];
  if (status.recordingStopped) out.push(stoppedAlert(status.recordingStopped, now));
  if (status.restarted) out.push(restartedAlert(status.restarted, now));
  const node = status.problems.find((p) => p.kind === "waitingForNode");
  if (node)
    out.push({
      key: "node",
      level: "error",
      title: "The desk's network outputs are silent",
      text: node.nodeHere
        ? "This server's IDN Node is there now, but the desk couldn't connect to it yet. It tries again every minute. If this stays: turn Cantor | Live off and on in Config when nobody needs the sound."
        : "This server's IDN Node isn't running, and nothing is sent unencrypted instead. The sound cards work. Start the Node, or restart the server.",
      detail: "A server that is to work without an IDN Node is told so with IDN_NODE=off.",
    });
  const saved = status.problems.filter((p) => p.kind === "notSaved");
  if (saved.length)
    out.push({
      key: "saved",
      level: "error",
      title: "The desk's changes aren't being saved",
      text: "The sound goes on, but changes made now are lost if the server restarts. Check the server's disk. This goes away once saving works again.",
      detail: saved.map((p) => `${p.file}: ${p.error}`).join("\n"),
    });
  // A recording that stopped says it all when it is about the same disk.
  const stopped = status.recordingStopped;
  const low = status.problems.find((p) => p.kind === "diskLow");
  if (low && !(stopped && (stopped.recording === low.recording || (stopped.freeBytes != null && stopped.freeBytes < FULL)))) out.push(diskAlert(low, rate));
  const late = status.problems.find((p) => p.kind === "recordingLate");
  if (late && stopped?.recording !== late.recording)
    out.push({
      key: "late",
      level: "warning",
      title: "The disk can't keep up with the recording",
      text: `“${late.recording}” goes on, but parts of it are lost if this lasts. Stop what else uses the server's disk, or record fewer channels.`,
      detail: "The Recordings page says how far behind the disk is and what was lost.",
    });
  const trouble = status.problems.find((p) => p.kind === "recordingTrouble");
  if (trouble)
    out.push({
      key: "trouble",
      level: "warning",
      title: "Trouble with the recording",
      text: `“${trouble.recording}” goes on, but part of it may not be on the disk. Check the server's disk.`,
      detail: `The desk says: ${trouble.error}`,
    });
  const failed = status.problems.filter((p) => p.kind === "pluginFailed");
  if (failed.length) out.push(pluginsAlert(failed, desk));
  const sound = status.problems.filter((p) => p.kind === "sound");
  if (sound.length) out.push(soundAlert(sound));
  return out;
}
