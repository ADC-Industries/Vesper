// Streams and recording, pure (unit tested): the words for a stream's or the recording's state,
// durations, bit rates and sizes, the disk's time left, the alerts, what Go live starts, the
// stream key field (write-only) and the destination and recording forms.
// Protocol: crates/protocol/README.md, "Transept" ▸ "Streams" and "Recording".

import type { StreamMix,
  PutTranseptDestination,
  RecordingContainer,
  StreamQuality,
  StreamService,
  TranseptAlert,
  TranseptDestination,
  TranseptDiskStatus,
  TranseptFormat,
  TranseptHealth,
  TranseptIngestStatus,
  TranseptInputEntry,
  TranseptIsoStatus,
  TranseptRecordingFile,
  TranseptRecordingSettings,
  TranseptRecordingStatus,
  TranseptStreamState,
  TranseptStreamsStatus,
} from "$protocol";
import type { ConfigSection } from "./logic";

// ---------------------------------------------------------------- choices

export const SERVICES: { value: StreamService; label: string }[] = [
  { value: "youTube", label: "YouTube" },
  { value: "facebook", label: "Facebook" },
  { value: "custom", label: "Custom" },
];

export const serviceName = (s: StreamService): string => SERVICES.find((x) => x.value === s)?.label ?? s;

/** The platforms' own ingests (the server fills them in when `url` is absent). */
export const YOUTUBE_INGEST = "rtmps://a.rtmps.youtube.com:443/live2";
export const YOUTUBE_BACKUP_INGEST = "rtmps://b.rtmps.youtube.com:443/live2?backup=1";
export const FACEBOOK_INGEST = "rtmps://live-api-s.facebook.com:443/rtmp";

const OWN_INGEST: Partial<Record<StreamService, string>> = { youTube: YOUTUBE_INGEST, facebook: FACEBOOK_INGEST };

/** Mbit/s at 1920 × 1080 and 30 fps. */
export const STREAM_MBPS: Record<StreamQuality, number> = { low: 3, standard: 4.5, high: 6, best: 9 };
export const RECORDING_MBPS: Record<StreamQuality, number> = { low: 8, standard: 12, high: 20, best: 40 };
export const QUALITIES: StreamQuality[] = ["low", "standard", "high", "best"];
const QUALITY_NAMES: Record<StreamQuality, string> = { low: "Low", standard: "Standard", high: "High", best: "Best" };
export const qualityName = (q: StreamQuality): string => QUALITY_NAMES[q];

export const CONTAINERS: { value: RecordingContainer; label: string; note: string }[] = [
  { value: "mp4", label: "MP4", note: "Opens everywhere. Written in fragments: a crash loses at most the last few seconds." },
  { value: "mkv", label: "MKV", note: "Keeps everything up to a crash; some editors want it converted first." },
];

const PIXELS: Record<TranseptFormat["resolution"], number> = {
  "1280x720": 1280 * 720,
  "1920x1080": 1920 * 1080,
  "2560x1440": 2560 * 1440,
  "3840x2160": 3840 * 2160,
  "1080x1920": 1080 * 1920,
  "1080x1080": 1080 * 1080,
};

/** A quality's bit rate at the program's format, as the server scales it (Mbit/s, 1 to 50 for
 *  a stream, 1 to 100 for a `recording`). */
export function scaledMbps(base: number, format: TranseptFormat | null | undefined, recording = false): number {
  if (!format) return base;
  const px = PIXELS[format.resolution] / (1920 * 1080);
  const fps = Number(format.fps) > 30 ? 1.5 : 1;
  return Math.min(recording ? 100 : 50, Math.max(1, Math.round(base * px * fps * 10) / 10));
}

// ---------------------------------------------------------------- numbers

/** `0:07`, `32:10`, `1:02:03`. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** `4.5 Mb/s`, `850 kb/s`. */
export function kbpsText(kbps: number): string {
  if (kbps >= 1000) return `${(kbps / 1000).toFixed(kbps >= 10000 ? 0 : 1)} Mb/s`;
  return `${Math.round(kbps)} kb/s`;
}

/** `412 GB`, `1.2 GB`, `640 MB` (decimal units, as disks are sold). */
export function bytesText(bytes: number): string {
  if (bytes >= 1e12) return `${(bytes / 1e12).toFixed(bytes >= 1e13 ? 0 : 1)} TB`;
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(bytes >= 1e11 ? 0 : 1)} GB`;
  if (bytes >= 1e6) return `${Math.round(bytes / 1e6)} MB`;
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} KB`;
  return `${Math.round(bytes)} B`;
}

/** `about 9 h`, `about 2 h 30 min`, `about 40 min`, `under a minute`. */
export function hoursText(hours: number): string {
  if (!Number.isFinite(hours)) return "a long time";
  const min = Math.floor(hours * 60);
  if (min < 1) return "under a minute";
  if (min < 60) return `about ${min} min`;
  const h = Math.floor(min / 60);
  const m = min % 60;
  if (h >= 10 || m < 5) return `about ${h} h`;
  return `about ${h} h ${Math.round(m / 5) * 5} min`;
}

// ---------------------------------------------------------------- states

export type Tone = "live" | "ok" | "warn" | "error" | "pending" | "idle";

/** A stream's (or an ingest's) state in words, and how it looks. */
export function streamState(s: { state: TranseptStreamState; health: TranseptHealth }): { text: string; tone: Tone } {
  switch (s.state) {
    case "connecting":
      return { text: "Connecting…", tone: "pending" };
    case "reconnecting":
      return { text: "Reconnecting", tone: "warn" };
    case "failed":
      return { text: "Failed", tone: "error" };
    default:
      return s.health === "ok" ? { text: "LIVE", tone: "live" } : s.health === "warning" ? { text: "LIVE · struggling", tone: "warn" } : { text: "LIVE · not sending", tone: "error" };
  }
}

/** A live destination's numbers on one line: what it sends, the dropped packets, how long it has run. */
export function streamNumbers(s: Pick<TranseptIngestStatus, "sentKbps" | "dropped" | "reconnects"> & { durationS?: number }): string {
  const parts = [kbpsText(s.sentKbps)];
  if (s.dropped) parts.push(`${s.dropped} dropped`);
  if (s.reconnects) parts.push(s.reconnects === 1 ? "1 reconnect" : `${s.reconnects} reconnects`);
  if (s.durationS !== undefined) parts.push(clock(s.durationS));
  return parts.join(" · ");
}

/** Why it isn't fine, if it isn't: the error while reconnecting or failed, else the problem while struggling. */
export function streamWhy(s: Pick<TranseptIngestStatus, "state" | "error" | "health" | "problem">): string | null {
  if ((s.state === "reconnecting" || s.state === "failed") && s.error) return s.error;
  if (s.health !== "ok" && s.problem) return s.problem;
  return null;
}

/** The recording's state: `REC 32:05`, `PAUSED 12:00`, or ready. */
export function recordingState(rec: TranseptRecordingStatus | undefined): { text: string; tone: Tone } {
  if (!rec) return { text: "Ready", tone: "idle" };
  if (rec.state === "failed") return { text: "Failed", tone: "error" };
  if (rec.paused) return { text: `PAUSED ${clock(rec.durationS)}`, tone: "warn" };
  if (rec.state === "connecting") return { text: "Starting…", tone: "pending" };
  return { text: `REC ${clock(rec.durationS)}`, tone: rec.health === "ok" ? "live" : "warn" };
}

/** The panel's clock: how long the stream has been live (the longest-running destination), or off air. */
export function airClock(status: TranseptStreamsStatus | null): { text: string; live: boolean } {
  const live = status?.streams.filter((s) => s.state !== "failed") ?? [];
  if (!live.length) return { text: "Off air", live: false };
  return { text: `LIVE ${clock(Math.max(...live.map((s) => s.durationS)))}`, live: true };
}

/** Destinations live now (connecting, live or reconnecting: not failed). */
export function liveIds(status: TranseptStreamsStatus | null): Set<string> {
  return new Set((status?.streams ?? []).filter((s) => s.state !== "failed").map((s) => s.destination));
}

/** What Go live starts: the ticked destinations that aren't live yet. */
export function toGoLive(destinations: TranseptDestination[], ticked: ReadonlySet<string>, status: TranseptStreamsStatus | null): string[] {
  const live = liveIds(status);
  return destinations.filter((d) => ticked.has(d.id) && !live.has(d.id)).map((d) => d.id);
}

/** A destination that can't go live as it is (a platform without a stream key), else null. */
export function cantGoLive(d: TranseptDestination): string | null {
  if (d.service !== "custom" && !d.keySet) return `${d.name} has no stream key: an admin adds it in Config ▸ Streaming.`;
  return null;
}

// ---------------------------------------------------------------- alerts

/** Errors first, then the oldest. */
export function sortedAlerts(alerts: TranseptAlert[]): TranseptAlert[] {
  return [...alerts].sort((a, b) => (a.level === b.level ? a.sinceMs - b.sinceMs : a.level === "error" ? -1 : b.level === "error" ? 1 : 0));
}

/** What is recorded on its own: `3 cameras (ISO)`, `2 cameras, 1 other (ISO)`. */
export function isosText(isos: readonly Pick<TranseptIsoStatus, "input">[]): string {
  const others = isos.filter((i) => i.input).length;
  const cams = isos.length - others;
  const parts = [cams || !others ? `${cams} ${cams === 1 ? "camera" : "cameras"}` : "", others ? (cams ? `${others} other` : `${others} ${others === 1 ? "input" : "inputs"}`) : ""];
  return `${parts.filter(Boolean).join(", ")} (ISO)`;
}

/** What an alert is about, for people: the destination's name, or Recording. */
export function alertAbout(a: Pick<TranseptAlert, "about">, names: ReadonlyMap<string, string>): string {
  if (a.about === "recording") return "Recording";
  return names.get(a.about) ?? "A stream";
}

// ---------------------------------------------------------------- disk

/** Under this much recording time left the panel warns (the server's `TRANSEPT_DISK_LOW_S`). */
export const DISK_LOW_S = 600;

/**
 * The recordings disk's free space and how long it lasts, as the server works it out
 * (`secondsLeft`: at the recording's own rate once it has run half a minute, else at what the
 * settings take, less the half of `minFreeGb` where a recording stops). `low`: the server's
 * (under ten minutes, or too little to start); `tooLittle`: less free than a recording needs to
 * start; `warn`: the words for under ten minutes.
 */
export function diskLeft(
  disk: TranseptDiskStatus | null | undefined,
): { text: string; hours: number | null; low: boolean; tooLittle: boolean; warn: string | null; current: boolean } | null {
  if (!disk) return null;
  if (disk.freeBytes === undefined) return { text: "Free space unknown", hours: null, low: false, tooLittle: false, warn: null, current: false };
  const current = disk.atCurrentRate;
  const hours = disk.secondsLeft === undefined ? Infinity : disk.secondsLeft / 3600;
  const when = current ? "at the current rate" : "at these settings";
  const tooLittle = disk.freeBytes < disk.neededBytes;
  const short = disk.secondsLeft !== undefined && disk.secondsLeft < DISK_LOW_S;
  const warn = short ? `Under ${DISK_LOW_S / 60} minutes of recording left on this disk` : null;
  return {
    text: `${bytesText(disk.freeBytes)} free · ${hoursText(hours)} of recording ${when}`,
    hours: Number.isFinite(hours) ? hours : null,
    low: disk.low,
    tooLittle,
    warn,
    current,
  };
}

// ---------------------------------------------------------------- the stream key

/** What the key field says about the kept key (never the key itself). */
export function keyText(d: Pick<TranseptDestination, "keySet" | "keyHint"> | null): string {
  if (!d?.keySet) return "No key";
  return d.keyHint ? `Set ••••${d.keyHint}` : "Set";
}

/** The key field: keep the kept key, type a new one, or remove it. */
export type KeyMode = "keep" | "replace" | "remove";

/** The `key` of a `PutTranseptDestination`: absent keeps it, `""` removes it, else the new key. */
export function keyPayload(mode: KeyMode, typed: string): string | undefined {
  if (mode === "remove") return "";
  if (mode === "replace") return typed.trim() || undefined;
  return undefined;
}

// ---------------------------------------------------------------- the destination form

export interface DestForm {
  name: string;
  service: StreamService;
  /** The ingest URL (custom; the platforms' own when empty). */
  url: string;
  backup: boolean;
  backupUrl: string;
  keyMode: KeyMode;
  key: string;
  quality: StreamQuality;
  adaptive: boolean;
  selected: boolean;
  /** The program, or the vertical version. */
  mix: StreamMix;
}

export type DestField = "name" | "url" | "backupUrl" | "key";
export type DestErrors = Partial<Record<DestField, string>>;

/** A new destination of `service`, named after it (numbered when the name is taken). */
export function newDestForm(service: StreamService, taken: string[]): DestForm {
  const base = service === "custom" ? "Stream" : serviceName(service);
  const lower = new Set(taken.map((n) => n.trim().toLowerCase()));
  let name = base;
  for (let i = 2; lower.has(name.toLowerCase()); i++) name = `${base} ${i}`;
  return { name, service, url: "", backup: false, backupUrl: "", keyMode: "replace", key: "", quality: "standard", adaptive: true, selected: true, mix: "main" };
}

/** The form for a destination as `GET` gives it (the key stays on the server). */
export function destFormFrom(d: TranseptDestination): DestForm {
  const own = OWN_INGEST[d.service];
  const backupOwn = d.service === "youTube" && d.backupUrl === YOUTUBE_BACKUP_INGEST;
  return {
    name: d.name,
    service: d.service,
    url: own && d.url === own ? "" : d.url,
    backup: !!d.backupUrl,
    backupUrl: backupOwn ? "" : (d.backupUrl ?? ""),
    keyMode: d.keySet ? "keep" : "replace",
    key: "",
    quality: d.quality,
    adaptive: d.adaptive,
    selected: d.selected,
    mix: d.mix ?? "main",
  };
}

/** Changes the service; a new name follows it while it was the old service's default. */
export function withService(f: DestForm, service: StreamService, taken: string[]): DestForm {
  const wasDefault = f.name === newDestForm(f.service, taken).name;
  const next = { ...f, service };
  if (wasDefault) next.name = newDestForm(service, taken).name;
  return next;
}

const URL_RE = /^(rtmps?|srt):\/\/\S{3,}$/;

/** The checks the server makes that the form can make first. */
export function validateDest(f: DestForm, taken: string[]): DestErrors {
  const e: DestErrors = {};
  const name = f.name.trim();
  if (!name || [...name].length > 64) e.name = "A name is 1–64 characters.";
  else if (taken.some((n) => n.trim().toLowerCase() === name.toLowerCase())) e.name = `There is a destination named "${name}" already.`;
  const url = f.url.trim();
  if (f.service === "custom" && !url) e.url = "Paste the server's ingest URL (rtmp://, rtmps:// or srt://).";
  else if (url && !URL_RE.test(url)) e.url = "The URL starts with rtmp://, rtmps:// or srt:// and has no spaces.";
  const backup = f.backupUrl.trim();
  if (f.backup && f.service !== "youTube" && !backup) e.backupUrl = "Paste the backup ingest's URL.";
  else if (f.backup && backup && !URL_RE.test(backup)) e.backupUrl = "The URL starts with rtmp://, rtmps:// or srt:// and has no spaces.";
  if (f.keyMode === "replace" && /\s/.test(f.key.trim())) e.key = "A stream key has no spaces in it.";
  return e;
}

/** A field the server named (`error.field`), on the form. */
export function destField(field: string | null | undefined): DestField | null {
  return field === "name" || field === "url" || field === "backupUrl" || field === "key" ? field : null;
}

/** The request body (`POST` / `PUT …/destinations`). */
export function destPayload(f: DestForm): PutTranseptDestination {
  const url = f.url.trim();
  const backupUrl = f.backupUrl.trim();
  const key = keyPayload(f.keyMode, f.key);
  return {
    name: f.name.trim(),
    service: f.service,
    ...(url ? { url } : {}),
    backup: f.backup,
    ...(f.backup && backupUrl ? { backupUrl } : {}),
    ...(key !== undefined ? { key } : {}),
    quality: f.quality,
    adaptive: f.adaptive,
    selected: f.selected,
    ...(f.mix === "vertical" ? { mix: f.mix } : {}),
  };
}

/** Where it sends, for the list: the platform, or the URL's server. */
export function destWhere(d: Pick<TranseptDestination, "service" | "url" | "backupUrl">): string {
  const own = OWN_INGEST[d.service];
  let where = own && d.url === own ? `${serviceName(d.service)}'s ingest` : d.url.replace(/^(\w+:\/\/[^/?]+).*$/, "$1");
  if (d.backupUrl) where += " + backup";
  return where;
}

// ---------------------------------------------------------------- the recording form

export interface RecordingForm {
  container: RecordingContainer;
  quality: StreamQuality;
  folder: string;
  name: string;
  splitMinutes: string;
  splitMb: string;
  iso: boolean;
  /** The cameras left out of it, and the other inputs recorded too (IDs). */
  isoWithout: string[];
  isoInputs: string[];
  autoRecord: boolean;
  minFreeGb: string;
  /** The vertical version beside the program. */
  vertical: boolean;
}

export type RecordingField = "folder" | "name" | "splitMinutes" | "splitMb" | "minFreeGb";
export type RecordingErrors = Partial<Record<RecordingField, string>>;

export function recordingFormFrom(r: TranseptRecordingSettings): RecordingForm {
  return {
    container: r.container,
    quality: r.quality,
    folder: r.folder ?? "",
    name: r.name,
    splitMinutes: String(r.splitMinutes),
    splitMb: String(r.splitMb),
    iso: r.iso,
    isoWithout: r.isoWithout ?? [],
    isoInputs: r.isoInputs ?? [],
    autoRecord: r.autoRecord,
    minFreeGb: String(r.minFreeGb),
    vertical: r.vertical ?? false,
  };
}

const whole = (s: string): number | null => (/^\d+$/.test(s.trim()) ? Number(s.trim()) : s.trim() === "" ? 0 : null);

/** An absolute folder on Linux (`/…`) or Windows (`D:\…`, `\\server\…`). */
const ABSOLUTE = /^(\/|[A-Za-z]:[\\/]|\\\\)/;

export function validateRecording(f: RecordingForm): RecordingErrors {
  const e: RecordingErrors = {};
  const name = f.name.trim();
  if (!name || [...name].length > 64) e.name = "The file names' start is 1–64 characters.";
  if (f.folder.trim() && !ABSOLUTE.test(f.folder.trim())) e.folder = "A whole folder path on the server, such as /srv/recordings or D:\\Recordings.";
  const mins = whole(f.splitMinutes);
  if (mins === null || mins > 1440) e.splitMinutes = "0 (never) to 1440 minutes.";
  const mb = whole(f.splitMb);
  if (mb === null || mb > 1_000_000) e.splitMb = "0 (never) to 1000000 MB.";
  const gb = Number(f.minFreeGb.trim());
  if (f.minFreeGb.trim() === "" || !Number.isFinite(gb) || gb < 0 || gb > 10_000) e.minFreeGb = "0–10000 GB.";
  return e;
}

export function recordingField(field: string | null | undefined): RecordingField | null {
  return field === "folder" || field === "name" || field === "splitMinutes" || field === "splitMb" || field === "minFreeGb" ? field : null;
}

export function recordingPayload(f: RecordingForm): TranseptRecordingSettings {
  const folder = f.folder.trim();
  return {
    container: f.container,
    quality: f.quality,
    ...(folder ? { folder } : {}),
    name: f.name.trim(),
    splitMinutes: whole(f.splitMinutes) ?? 0,
    splitMb: whole(f.splitMb) ?? 0,
    iso: f.iso,
    // (Sorted: ticked in another order is no change.)
    ...(f.isoWithout.length ? { isoWithout: [...f.isoWithout].sort() } : {}),
    ...(f.isoInputs.length ? { isoInputs: [...f.isoInputs].sort() } : {}),
    autoRecord: f.autoRecord,
    minFreeGb: Number(f.minFreeGb.trim()),
    vertical: f.vertical,
  };
}

export const sameRecording = (a: TranseptRecordingSettings, b: TranseptRecordingSettings): boolean =>
  JSON.stringify(recordingPayload(recordingFormFrom(a))) === JSON.stringify(recordingPayload(recordingFormFrom(b)));

/** The inputs besides cameras that can be recorded on their own: moving pictures. */
export const recordableInputs = <T extends Pick<TranseptInputEntry, "source">>(inputs: readonly T[]): T[] =>
  inputs.filter((i) => i.source.kind === "screen" || i.source.kind === "network");

/** `list` with `id` in it or not. */
export const withId = (list: readonly string[], id: string, on: boolean): string[] => (on ? [...list.filter((x) => x !== id), id] : list.filter((x) => x !== id));

/** How many files of their own the ticks make. */
export function isoCount(f: Pick<RecordingForm, "iso" | "isoWithout" | "isoInputs">, cameras: readonly { id: string }[], inputs: readonly Pick<TranseptInputEntry, "id" | "source">[]): number {
  if (!f.iso) return 0;
  return cameras.filter((c) => !f.isoWithout.includes(c.id)).length + recordableInputs(inputs).filter((i) => f.isoInputs.includes(i.id)).length;
}

const VERTICAL_1080 = "1080x1920";

/** What an hour of recording takes (bytes), as the server works it out: each file, and all of them. */
export function hourOfRecording(
  f: Pick<RecordingForm, "quality" | "vertical">,
  isos: number,
  format: TranseptFormat | null | undefined,
  verticalOn: boolean,
): { each: number; all: number } {
  const hour = (of: TranseptFormat | null | undefined) => ((scaledMbps(RECORDING_MBPS[f.quality], of, true) * 1e6 + 160e3) / 8) * 3600;
  const each = hour(format);
  const vertical = f.vertical && verticalOn ? hour(format && { ...format, resolution: VERTICAL_1080 }) : 0;
  return { each, all: each * (1 + isos) + vertical };
}

/** An example file name: `Transept 2026-12-06 10-30-00.mp4`, with the parts it makes. */
export function fileNameExample(f: Pick<RecordingForm, "name" | "container" | "iso" | "splitMinutes" | "splitMb">, when = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  const stamp = `${when.getFullYear()}-${p(when.getMonth() + 1)}-${p(when.getDate())} ${p(when.getHours())}-${p(when.getMinutes())}-${p(when.getSeconds())}`;
  const base = `${f.name.trim() || "Transept"} ${stamp}`;
  let s = `${base}.${f.container}`;
  if (f.iso) s += `, and ${base} - Cam 1.${f.container} for each camera ticked`;
  if ((whole(f.splitMinutes) ?? 0) > 0 || (whole(f.splitMb) ?? 0) > 0) s += `; new parts as ${base}-2.${f.container}, …`;
  return s;
}

/** The recordings list's length column. */
export function fileLength(f: Pick<TranseptRecordingFile, "durationS" | "recording">): string {
  if (f.recording) return "Recording…";
  return f.durationS === undefined ? "—" : clock(f.durationS);
}

// ---------------------------------------------------------------- the Config page's lock banner

/** What is going out now: `streaming and recording`, `streaming`, `recording`, or null. */
export function goingOut(status: TranseptStreamsStatus | null): string | null {
  if (!status?.busy) return null;
  const streaming = liveIds(status).size > 0;
  const recording = !!status.recording;
  if (streaming && recording) return "streaming and recording";
  if (streaming) return "streaming";
  if (recording) return "recording";
  return "streaming or recording";
}

/** The Config page's lock banner while something goes out (null: nothing locked here). */
export function configLock(section: ConfigSection, status: TranseptStreamsStatus | null): string | null {
  const what = goingOut(status);
  if (!what) return null;
  if (section === "output") return `Transept is ${what}. The output can't change until ${what.includes(" and ") ? "both are" : "it is"} stopped.`;
  if (section === "streaming" && liveIds(status).size) return "Streaming now. A destination that's live can't change until it stops; the others can.";
  if (section === "recording" && status?.recording) return "Recording now. Changes apply to the next recording.";
  return null;
}
