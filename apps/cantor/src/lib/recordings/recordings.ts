// Cantor Live's recording and virtual soundcheck, pure (unit tested): what the desk's state says
// about the recording being made (`record`) and the soundcheck (`soundcheck`), read
// defensively (the engine's own JSON, `CantorState.desk`); the desk commands that drive them
// (IDN's own: `record_start`, `soundcheck`, `soundcheck_transport`, …, through `PATCH /cantor`);
// and the list's words (lengths, sizes, dates) and waveform drawing.

import type { CantorCommand, CantorMarker, CantorPeaks, CantorRecording } from "$protocol";

/** The recording being made (the state's `record`). */
export interface RecordNow {
  /** Its folder's name (what the desk names it by). */
  name: string;
  /** Its length so far, seconds, when the state was read. */
  seconds: number;
  /** Where it is on the desk's clock (where a marker set now goes), when the state was read.
   *  `seconds`, what the files hold, can stand still behind a slow disk. */
  position: number;
  bytes: number;
  tracks: number;
  /** Blocks the recorder dropped (the disk too slow). */
  dropped: number;
  /** How far the writing is behind now, seconds. */
  lag: number;
  error: string | null;
}

/** The virtual soundcheck (the state's `soundcheck`). */
export interface SoundcheckNow {
  /** The recording it plays (folder name). */
  name: string;
  playing: boolean;
  /** Where it is, recording seconds, when the state was read. */
  position: number;
  /** The recording's length, seconds. */
  seconds: number;
  /** The whole recording loops. */
  loop: boolean;
  /** The section looped at a speed, pitch kept (null: none). */
  section: { from: number; to: number; speed: number } | null;
  /** The desk inputs it plays to, track by track. */
  inputs: number[];
  /** Each desk channel (from 1 at 0) kept live: its input from the stage, not the recording. */
  live: boolean[];
  /** The tracks' labels ("Lead vocal → In 3"). */
  tracks: string[];
  ended: boolean;
  error: string | null;
}

const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const num = (v: unknown, d = 0): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

/** The recording being made, from the desk's state (null: none). */
export function readRecord(desk: unknown): RecordNow | null {
  const r = obj(obj(desk)?.record);
  const name = str(r?.folder);
  if (!r || !name) return null;
  return {
    name,
    position: num(r.position_s, num(r.seconds, num(r.running_s))),
    seconds: num(r.seconds, num(r.running_s)),
    bytes: num(r.bytes),
    tracks: num(r.tracks),
    dropped: num(r.dropped_blocks),
    lag: num(r.lag_s),
    error: str(r.error),
  };
}

/** The soundcheck, from the desk's state (null: off, the stage live). */
export function readSoundcheck(desk: unknown): SoundcheckNow | null {
  const s = obj(obj(desk)?.soundcheck);
  const name = str(s?.name);
  if (!s || !name) return null;
  const sec = obj(s.section);
  return {
    name,
    playing: s.playing === true,
    position: num(s.position),
    seconds: num(s.seconds),
    loop: s.loop === true,
    section: sec ? { from: num(sec.from), to: num(sec.to), speed: num(sec.speed, 1) } : null,
    inputs: arr(s.inputs).map((x) => num(x)),
    live: arr(s.live).map((x) => x === true),
    tracks: arr(s.tracks).map((x) => str(x) ?? ""),
    ended: s.ended === true,
    error: str(s.error),
  };
}

/** Where a running clock is now: `at` seconds when read `readMs` ago, going at `rate`. */
export function clockNow(at: number, readAtMs: number, nowMs: number, rate = 1): number {
  return at + (Math.max(0, nowMs - readAtMs) / 1000) * rate;
}

/** The soundcheck's place now, as the scrub bar shows it (between reads of the state): moving
 *  while it plays (at the section's speed, turning at its end), held while paused. */
export function soundcheckAt(s: SoundcheckNow, readAtMs: number, nowMs: number): number {
  if (!s.playing) return s.position;
  const sec = s.section;
  let p = clockNow(s.position, readAtMs, nowMs, sec?.speed ?? 1);
  if (sec && sec.to > sec.from && p >= sec.to) p = sec.from + ((p - sec.from) % (sec.to - sec.from));
  else if (s.loop && s.seconds > 0) p %= s.seconds;
  return Math.min(p, s.seconds || p);
}

/** `1:02:03`, `2:03`, `0:07`. */
export function clockText(seconds: number): string {
  const t = Math.max(0, Math.floor(seconds));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = t % 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** `1.9 GB`, `340 MB`, `12 kB`; a dash when not known. */
export function sizeText(bytes: number | null | undefined): string {
  if (bytes == null) return "—";
  const units = ["bytes", "kB", "MB", "GB", "TB"];
  let v = bytes;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return i === 0 ? `${v} bytes` : `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

/** The desk's start time ("2026-12-16 09.30") as people read it ("2026-12-16 09:30"). */
export function startedText(started: string | null | undefined): string {
  if (!started) return "—";
  return started.replace(/(\d{2})\.(\d{2})(?!\d)/, "$1:$2");
}

/** `3 tracks`, `1 track`. */
export const tracksText = (n: number): string => `${n} ${n === 1 ? "track" : "tracks"}`;

/** The channels recorded by default: every channel on the desk (not parked), in order. */
export function channelsInUse(channels: readonly { n: number; parked: boolean }[]): number[] {
  return channels.filter((c) => !c.parked).map((c) => c.n);
}

/** `record_start`: `channels` (from 1; every channel on the desk when it is all of them, which
 *  the desk takes as `null`) and the recording's name (blank: the date and time). */
export function recordStart(channels: readonly number[], inUse: readonly number[], name = ""): CantorCommand {
  const all = channels.length === inUse.length && channels.every((c) => inUse.includes(c));
  const body: Record<string, unknown> = { channels: all ? null : [...channels].sort((a, b) => a - b) };
  if (name.trim()) body.name = name.trim();
  return { cmd: "record_start", body };
}

export const recordStop = (): CantorCommand => ({ cmd: "record_stop", body: {} });

/** The soundcheck on a recording (paused at its start), or off (`null`: the stage live again). */
export const soundcheck = (name: string | null): CantorCommand => ({ cmd: "soundcheck", body: name ? { name } : {} });

export type TransportAction = "play" | "pause" | "locate" | "loop";

/** The soundcheck's transport: play, pause, locate (`seconds`), loop the whole (`on`). */
export function transport(action: TransportAction, value?: number | boolean): CantorCommand {
  const body: Record<string, unknown> = { action };
  if (action === "locate") body.seconds = Math.max(0, Number(value ?? 0));
  if (action === "loop") body.on = value === true;
  return { cmd: "soundcheck_transport", body };
}

/** Stop: paused and back to the start. */
export const stopCommands = (): CantorCommand[] => [transport("pause"), transport("locate", 0)];

/** Keeps channel `n` live (its stage input) during the soundcheck, or back to the recording. */
export const keepLive = (n: number, live: boolean): CantorCommand => ({ cmd: "soundcheck_live", body: { n, live } });

/** The slowest and fastest a section loops (pitch kept). */
export const LOOP_SPEEDS = { min: 0.5, max: 1.5 } as const;

/** A section of the recording looped at `speed` (0.5–1.5×, pitch kept), or let go (`null`). */
export function sectionLoop(section: { from: number; to: number; speed: number } | null): CantorCommand {
  if (!section) return { cmd: "soundcheck_loop", body: { on: false } };
  const speed = Math.round(Math.min(LOOP_SPEEDS.max, Math.max(LOOP_SPEEDS.min, section.speed)) * 100) / 100;
  const from = Math.max(0, Math.min(section.from, section.to));
  const to = Math.max(section.from, section.to);
  return { cmd: "soundcheck_loop", body: { from: round3(from), to: round3(to), speed, on: true } };
}

const round3 = (v: number) => Math.round(v * 1000) / 1000;

/** The desk as recording `recording` started, saved as snapshot `name` (a new one). */
export const snapshotFromRecording = (recording: string, name: string): CantorCommand => ({
  cmd: "snapshot_from_recording",
  body: { recording, name: name.trim() },
});

/** The snapshot's name offered for "Load the desk from this recording": "As <title>", within the
 *  desk's 64 characters, made new beside the snapshots kept ("As Sunday (2)"). */
export function snapshotNameFor(title: string, kept: readonly string[]): string {
  const base = `As ${title}`.slice(0, 64).trim();
  if (!kept.includes(base)) return base;
  for (let i = 2; ; i++) {
    const tail = ` (${i})`;
    const name = `${base.slice(0, 64 - tail.length).trim()}${tail}`;
    if (!kept.includes(name)) return name;
  }
}

/** `GET /cantor/peaks`' path: one track (its channel) or every track, about `points` pairs. */
export function peaksPath(recording: string, points: number, track?: number): string {
  const q = new URLSearchParams({ recording, points: String(Math.max(1, Math.round(points))) });
  if (track !== undefined) q.set("track", String(track));
  return `/cantor/peaks?${q.toString()}`;
}

/** An SVG path of a waveform (min/max pairs, −127…127) filling `width` × `height`, centred. */
export function wavePath(p: Pick<CantorPeaks, "min" | "max">, width: number, height: number, totalPairs?: number): string {
  const n = Math.max(p.max.length, p.min.length);
  if (n === 0 || width <= 0 || height <= 0) return "";
  const pairs = Math.max(n, totalPairs ?? n);
  const mid = height / 2;
  const y = (v: number) => mid - (Math.max(-127, Math.min(127, v)) / 127) * mid;
  const x = (i: number) => (i / pairs) * width;
  let top = `M${x(0).toFixed(1)},${y(p.max[0] ?? 0).toFixed(1)}`;
  for (let i = 1; i < n; i++) top += `L${x(i).toFixed(1)},${y(p.max[i] ?? 0).toFixed(1)}`;
  let bottom = "";
  for (let i = n - 1; i >= 0; i--) bottom += `L${x(i).toFixed(1)},${y(p.min[i] ?? 0).toFixed(1)}`;
  return `${top}${bottom}Z`;
}

/** The share of a growing recording's waveform drawn (its frames so far of what the bar shows). */
export function pairsFor(p: Pick<CantorPeaks, "frames" | "level">, seconds: number, rate: number): number {
  const frames = Math.max(p.frames, Math.round(seconds * rate));
  return Math.max(1, Math.ceil(frames / Math.max(1, p.level)));
}

/** A recording's place, in words. */
export const placeText = (r: Pick<CantorRecording, "place" | "inCloud">): string => (r.inCloud ? "In the cloud" : r.place === "library" ? "Media library" : "Desk folder");

/** Why rename and delete aren't offered for a recording (null: they are). */
export function editBlocked(r: Pick<CantorRecording, "place" | "growing" | "name">, soundcheckName: string | null): string | null {
  if (r.growing) return "Still being recorded";
  if (r.place !== "library") return "Only recordings in the media library can be renamed or deleted (this server keeps it in the desk's own folder)";
  if (soundcheckName === r.name) return "It plays in the soundcheck now";
  return null;
}

/** Whether channel `channel` (from 1) is kept live in soundcheck `s`: the state's `live` goes
 *  channel by channel, the desk's every channel (and stays as set from one soundcheck to the
 *  next). */
export function isLive(s: Pick<SoundcheckNow, "live">, channel: number): boolean {
  return s.live[channel - 1] === true;
}

/** A section's default: from the playhead, 30 s long (to the recording's end at most). */
export function defaultSection(position: number, seconds: number): { from: number; to: number } {
  const from = Math.max(0, Math.min(position, Math.max(0, seconds - 1)));
  return { from: round3(from), to: round3(Math.min(seconds, from + 30)) };
}

// ---- Markers (Cantor Live 3) ----

/** The colours offered for a marker (the first: the default red of one placed by hand). */
export const MARKER_SWATCHES = ["#e5484d", "#f5a524", "#3d8bfd", "#2ec27e", "#9a6dd7", "#e6e6e6"] as const;

/** Each automatic marker's colour by what it marks. */
const KIND_COLORS: Record<string, string> = {
  section: "#f5a524",
  song: "#3d8bfd",
  scripture: "#2ec27e",
  presentation: "#9a6dd7",
};

/** The colour a marker is drawn in: its own, else its kind's, else the default. */
export function markerColor(m: Pick<CantorMarker, "color" | "kind">): string {
  return m.color ?? (m.kind ? KIND_COLORS[m.kind] : undefined) ?? MARKER_SWATCHES[0];
}

/** Who placed a marker, in words: "Vesper" (dropped as the show ran) or the name. */
export function markerByText(m: Pick<CantorMarker, "by" | "kind">): string {
  if (m.by === "Vesper" && m.kind) return "Placed by Vesper as the show ran";
  return m.by ? `Placed by ${m.by}` : "";
}

/** The marker nearest before `seconds` (null: none), for "previous marker". */
export function markerBefore(markers: readonly CantorMarker[], seconds: number, slack = 0.5): CantorMarker | null {
  let best: CantorMarker | null = null;
  for (const m of markers) if (m.at < seconds - slack && (!best || m.at > best.at)) best = m;
  return best;
}

/** The marker nearest after `seconds` (null: none). */
export function markerAfter(markers: readonly CantorMarker[], seconds: number, slack = 0.05): CantorMarker | null {
  let best: CantorMarker | null = null;
  for (const m of markers) if (m.at > seconds + slack && (!best || m.at < best.at)) best = m;
  return best;
}

/** Whether a key press is someone typing (a text field, a select, an editable element): the
 *  page's keys (M for a marker) leave it alone. */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as { tagName?: string; isContentEditable?: boolean } | null;
  if (!el?.tagName) return false;
  return el.isContentEditable === true || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
}
