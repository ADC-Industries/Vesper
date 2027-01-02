// Cloud backup's logic (the server's `/site/cloud-backup`, admins only): the draft of the
// setting and the body it sends, what is missing, the site's scheduled backups, and the status in
// plain words (each machine's jobs: last and next copy, the warnings, the "nothing to copy" note),
// the alerts (copies failing now, copies late) and the read-back check ("Test my backup": its
// progress and its report). Where copies go is a storage location: storage.ts.

import { NONE_ACKED, cloudKey, type Acked } from "@vesper/client/site";
import type { CloudBackup, CloudBackupPut, CloudBackupSettings, CloudJob, CloudMachine, CloudVerifyReport, CloudVerifyResult, CloudVerifyRunning, CodexExportStatus, SiteBackups, SiteEvent } from "$protocol";

export type Status = "ok" | "warn" | "error" | "off";

/** Each job's name in plain words. */
export const JOB_NAMES: Record<string, string> = {
  site: "Site backups",
  library: "Media library",
  recordings: "Recordings",
  "recordings-voice": "Voice recordings",
  "recordings-desk": "Cantor | Live recordings",
  "recordings-switcher": "Transept recordings",
  "settings-desk": "Cantor | Live settings",
  "settings-switcher": "Transept settings",
  "settings-display": "Display settings",
};
export const jobName = (n: string) => JOB_NAMES[n] ?? n;

export const KEEP_DAYS_MAX = 3650;
/** The most days a copy may go unfinished before it is called late (the server's `CLOUD_OVERDUE_DAYS_MAX`). */
export const OVERDUE_DAYS_MAX = 365;
/** Days before a copy is called late, unless set otherwise. */
export const OVERDUE_DAYS_DEFAULT = 2;
/** The share of a copy's files that may vanish at once before a run is held back, unless set otherwise. */
export const HOLD_BACK_DEFAULT = 50;

export interface CloudDraft {
  on: boolean;
  /** The storage location's id ("" none chosen). */
  location: string;
  /** The folder in the location everything goes under. */
  folder: string;
  fromHour: number;
  toHour: number;
  keepDays: number;
  /** Days a copy may go unfinished before it is called late (0: don't warn). */
  overdueDays: number;
  site: boolean;
  library: boolean;
  recordings: boolean;
  /** The daily copies of the programs' settings (they may hold stream keys). */
  programSettings: boolean;
  /** Hold a run back when more than this share (0–100 %) of a copy's files are gone at once. */
  holdBackPercent: number;
}

/** The settings as a draft. */
export const draftOf = (s: CloudBackupSettings): CloudDraft => ({ ...s });

/** A first draft when nothing is set: 1:00–5:00, 30 days, late after 2 days, held back past
 *  50 %, everything but the programs' settings (they may hold stream keys). */
export const freshDraft = (): CloudDraft => ({
  on: false,
  location: "",
  folder: "Vesper backup",
  fromHour: 1,
  toHour: 5,
  keepDays: 30,
  overdueDays: OVERDUE_DAYS_DEFAULT,
  site: true,
  library: true,
  recordings: true,
  programSettings: false,
  holdBackPercent: HOLD_BACK_DEFAULT,
});

/** What is missing or wrong, by field. */
export function problems(d: CloudDraft): Record<string, string> {
  const p: Record<string, string> = {};
  if (d.on && !d.location) p.location = "Choose where copies go first.";
  if (!Number.isInteger(d.keepDays) || d.keepDays < 0 || d.keepDays > KEEP_DAYS_MAX) p.keepDays = `0 to ${KEEP_DAYS_MAX} days.`;
  if (!Number.isInteger(d.overdueDays) || d.overdueDays < 0 || d.overdueDays > OVERDUE_DAYS_MAX) p.overdueDays = `0 to ${OVERDUE_DAYS_MAX} days (0: don't warn).`;
  if (!Number.isInteger(d.holdBackPercent) || d.holdBackPercent < 0 || d.holdBackPercent > 100) p.holdBackPercent = "0 to 100 %.";
  if (d.on && !d.site && !d.library && !d.recordings && !d.programSettings) p.what = "Choose at least one thing to back up.";
  return p;
}

/** The `PUT` body: the whole setting. */
export const bodyOf = (d: CloudDraft): CloudBackupPut => ({ ...d, folder: d.folder.trim() });

/** Whether the draft differs from the settings. */
export function changed(d: CloudDraft, s: CloudBackupSettings): boolean {
  const b = bodyOf(d);
  return (Object.keys(s) as (keyof CloudBackupSettings)[]).some((k) => b[k] !== s[k]);
}

/** Whether the site's backups are missing where the cloud copy needs them: without them a lost
 *  server can't be brought back. */
export const siteBackupsMissing = (cb: CloudBackup): boolean => cb.settings.on && cb.settings.site && !cb.siteBackups.on;

/** The scheduled backups' state in one line. */
export function siteBackupsLine(b: SiteBackups, nowMs = Date.now()): { status: Status; text: string } {
  if (b.lastError) return { status: "error", text: `The last one failed: ${b.lastError}` };
  if (!b.on) return { status: "off", text: b.lastAt ? `Off · last made ${whenText(b.lastAt, nowMs)}` : "Off" };
  return { status: "ok", text: b.lastAt ? `Last made ${whenText(b.lastAt, nowMs)}` : "On · the first is made within minutes" };
}

const two = (n: number) => String(n).padStart(2, "0");
export const hourText = (h: number) => `${two(h)}:00`;

/** The hours in words. */
export function hoursLine(from: number, to: number): string {
  return from === to ? "Any time of day" : `${hourText(from)}–${hourText(to)} (the server's time)`;
}

/** Bytes in a short form. */
export function bytesText(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

/** A time (Unix seconds) relative to now, in words. */
export function whenText(unix: number, nowMs = Date.now()): string {
  const d = Math.round((nowMs - unix * 1000) / 60_000);
  if (d >= 0) {
    if (d < 1) return "just now";
    if (d < 60) return `${d} min ago`;
    if (d < 48 * 60) return `${Math.round(d / 60)} h ago`;
    return `${Math.round(d / 1440)} days ago`;
  }
  const a = -d;
  if (a < 60) return `in ${Math.max(1, a)} min`;
  return `in ${Math.round(a / 60)} h`;
}

/** A moment (Unix seconds) as a date and time in this PC's language and time zone. */
export function dateText(unix: number): string {
  return new Date(unix * 1000).toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

/** "1 copy" / "3 copies". */
export const copies = (n: number) => `${n} ${n === 1 ? "copy" : "copies"}`;

/** When the next copy may start, in words: a retry, else the next start of the hours. */
export function nextLine(j: CloudJob, s: CloudBackupSettings, nowMs = Date.now()): string {
  if (j.held) return "After the restore";
  if (j.running) return "Copying now";
  if (j.retryAt) return `Tried again ${whenText(j.retryAt, nowMs)}`;
  if (!s.on) return "Off";
  return s.fromHour === s.toHour ? "Within the day" : `Next night from ${hourText(s.fromHour)}`;
}

/** A job's state in one line, with its dot: a copy failing now (red) or late (amber) first. */
export function jobLine(j: CloudJob, nowMs = Date.now()): { status: Status; text: string } {
  if (j.running) return { status: "ok", text: `Copying · ${j.files} files, ${bytesText(j.bytes)} so far` };
  if (j.held) return { status: "off", text: "Held while a restore brings its files" };
  if (j.failing && j.locationFailed) return { status: "error", text: "Waiting for the storage location: it can't be used now" };
  if (j.failing) return { status: "error", text: `${j.failedAt ? `Failing since ${dateText(j.failedAt)}` : "Failing"}: ${j.lastError ?? "the last copy failed"}` };
  if (j.overdue) return { status: "warn", text: j.lastOk ? `Late: last copied ${whenText(j.lastOk, nowMs)}` : "Late: never copied" };
  if (j.note) return { status: "off", text: j.note.replace(/^nothing to copy: ?/i, "Nothing to copy: ") };
  if (j.warning) return { status: "warn", text: j.lastOk ? `Copied ${whenText(j.lastOk, nowMs)}, with a warning` : "Not finished yet" };
  if (j.lastOk) return { status: "ok", text: `Copied ${whenText(j.lastOk, nowMs)} · ${j.files} files, ${bytesText(j.bytes)}` };
  return { status: "off", text: "Not copied yet" };
}

/** A failure that is over (a later copy finished): shown small and grey, not as an error. */
export function pastFailure(j: CloudJob): string | null {
  if (j.failing || !j.lastError) return null;
  return `Last failure${j.failedAt ? ` ${dateText(j.failedAt)}` : ""}: ${j.lastError}`;
}

/** A machine's state in one line: its copies failing now or late come first. */
export function machineLine(m: CloudMachine): { status: Status; text: string } {
  if (m.problem) return { status: "error", text: m.problem };
  if (m.planError) return { status: "error", text: `Its backup plan can't be used: ${m.planError}` };
  const offline = !m.here && !m.online ? " · offline" : "";
  const failing = m.jobs.filter((j) => j.failing && !j.running);
  if (failing.length) return { status: "error", text: `Failing: ${failing.map((j) => jobName(j.name)).join(", ")}${offline}` };
  const late = m.jobs.filter((j) => j.overdue && !j.running);
  if (late.length) return { status: "warn", text: `Late: ${late.map((j) => jobName(j.name)).join(", ")}${offline}` };
  if (!m.here && !m.online) return { status: "off", text: m.jobs.length ? "Offline · as it last said" : "Offline" };
  if (m.holds && !m.holds.library && !m.holds.recordings && !m.holds.settings && !m.holds.sync) return { status: "off", text: "Nothing to copy on it" };
  if (!m.here && !m.holds) return { status: "off", text: "Asked what it holds…" };
  if (m.jobs.some((j) => j.running)) return { status: "ok", text: "Copying" };
  return { status: "ok", text: m.here ? "Ready" : "Online" };
}

/** The machines that were removed from the site lately (by the site's events): each had the
 *  location's sign-in, so its keys should be changed. */
export function removedMachines(events: readonly Pick<SiteEvent, "name" | "machine" | "fingerprint">[]): string[] {
  const out: string[] = [];
  for (const e of events) {
    if (e.name !== "device_revoked") continue;
    const n = e.machine || (e.fingerprint ? e.fingerprint.slice(0, 12) : "A machine");
    if (!out.includes(n)) out.push(n);
  }
  return out;
}

/** The banner when the location set can't be used (removed, or its sign-in can't be read here). */
export function locationBanner(cb: CloudBackup | null): { title: string; detail: string } | null {
  if (!cb?.locationError || !cb.settings.location) return null;
  return { title: "The backup can't use its storage location", detail: `Set the location's sign-in again, or choose another one below. (${cb.locationError})` };
}

/** The page's state at a glance: what to show at the top. */
export function overall(cb: CloudBackup | null): "missing" | "off" | "unset" | "on" {
  if (!cb) return "unset";
  if (cb.program.needed && !cb.program.installed) return "missing";
  if (!cb.settings.location) return "unset";
  return cb.settings.on ? "on" : "off";
}

/** Every warning of every job, with its machine (a file too large for the hours, a copy cut off). */
export function warnings(cb: CloudBackup | null): { machine: string; job: string; text: string }[] {
  if (!cb) return [];
  return cb.machines.flatMap((m) => m.jobs.filter((j) => j.warning).map((j) => ({ machine: m.name, job: jobName(j.name), text: j.warning ?? "" })));
}

/** Why a nightly backup holds no songs, playlists and server settings, or last night's: they travel
 *  in the Codex's nightly export, which the "Program settings" copy takes along, once a night: an
 *  export made after the copies began goes the night after. Null while the backup is off, or when
 *  all is well or not known yet. `codex`: it is put right in the Codex tab, not here. */
export function exportGap(cb: CloudBackup | null, st: Pick<CodexExportStatus, "settings" | "passphraseSet"> | null): { title: string; text: string; codex: boolean } | null {
  if (!cb?.settings.on || !cb.settings.location || !st) return null;
  const title = "Songs, playlists and the server's settings aren't in this backup.";
  const why: string[] = [];
  if (!st.settings.enabled) why.push("turn on Nightly exports");
  if (!st.passphraseSet) why.push("store a passphrase for them");
  if (why.length) return { title, text: `They are copied from the Codex's nightly exports. In the Codex tab, ${why.join(" and ")}.`, codex: true };
  if (!cb.settings.programSettings) return { title, text: "They go with Program settings: turn that on under Nightly copies below.", codex: false };
  const { fromHour: from, toHour: to } = cb.settings;
  const hour = Number(st.settings.time.slice(0, 2));
  const during = from < to ? hour >= from && hour < to : from > to && (hour >= from || hour < to);
  if (during) return { title: "Songs, playlists and the server's settings reach the backup a night late.", text: `The Codex's nightly export is made at ${st.settings.time}, after the copies begin at ${String(from).padStart(2, "0")}:00. In the Codex tab, set it earlier.`, codex: true };
  return null;
}

export interface CopyAlert {
  key: string;
  /** One that fails and is late too: acknowledged as both. */
  also?: string[];
  machine: string;
  job: string;
}

/** The copies failing now and the ones late (a copy that is both counts as failing; one
 *  running now isn't counted until it ends), with their machine; without those acknowledged. */
export function alerts(cb: CloudBackup | null, acked: Acked = NONE_ACKED): { failing: CopyAlert[]; late: CopyAlert[] } {
  const failing: CopyAlert[] = [];
  const late: CopyAlert[] = [];
  for (const m of cb?.machines ?? [])
    for (const j of m.jobs) {
      if (j.running) continue;
      const key = (how: "failing" | "late") => cloudKey(m.fingerprint, j.name, how);
      const of = { machine: m.name, job: jobName(j.name) };
      if (j.failing && !acked.has(key("failing"))) failing.push({ key: key("failing"), ...(j.overdue ? { also: [key("late")] } : {}), ...of });
      else if (j.overdue && !acked.has(key("late"))) late.push({ key: key("late"), ...of });
    }
  return { failing, late };
}

/** The one banner at the top of the tab: how many copies fail and how many are late; null when none. */
export function alertBanner(cb: CloudBackup | null): { status: "error" | "warn"; title: string; detail: string } | null {
  const { failing, late } = alerts(cb);
  if (!failing.length && !late.length) return null;
  const parts: string[] = [];
  if (failing.length) parts.push(`${copies(failing.length)} ${failing.length === 1 ? "is" : "are"} failing`);
  if (late.length) parts.push(failing.length ? `${late.length} ${late.length === 1 ? "is" : "are"} late` : `${copies(late.length)} ${late.length === 1 ? "is" : "are"} late`);
  const title = parts.join(" and ");
  const names = [...failing, ...late].map((a) => `${a.machine} · ${a.job}`).join("; ");
  const what = failing.length ? "See the machines below for why." : "No copy of them has finished lately: check the machines below are on and online during the hours.";
  return { status: failing.length ? "error" : "warn", title: `${title[0]?.toUpperCase()}${title.slice(1)}`, detail: `${names}. ${what}` };
}

/** The page's entry on the left gets a dot: red while a copy fails, amber while one is late. */
export function tabDot(cb: CloudBackup | null, acked: Acked = NONE_ACKED): "error" | "warn" | null {
  const { failing, late } = alerts(cb, acked);
  return failing.length ? "error" : late.length ? "warn" : null;
}

/** The read-back check under way, in words. */
export function verifyRunningText(r: CloudVerifyRunning): string {
  if (!r.of) return "Starting the check…";
  return `Checking copy ${Math.min(r.done + 1, r.of)} of ${r.of}`;
}

/** A "files" count. */
const filesText = (n: number) => `${n} ${n === 1 ? "file" : "files"}`;

/** A finished read-back check's headline, in plain words. */
export function verifyHeadline(r: CloudVerifyReport, nowMs = Date.now()): { status: Status; text: string; detail: string } {
  const when = `checked ${whenText(Math.round(r.started + r.tookMs / 1000), nowMs)}`;
  const read = `${filesText(r.checked)}, ${bytesText(r.bytes)} read`;
  if (r.error) return { status: "error", text: `The check couldn't run: ${r.error}`, detail: `Tried ${whenText(r.started, nowMs)}.` };
  if (r.stopped) {
    const found = r.failed ? ` ${r.failed} of them ${r.failed === 1 ? "has" : "have"} problems.` : "";
    return { status: "warn", text: `The check was stopped before the end: ${copies(r.copies)} checked.${found}`, detail: `${read}, ${when}.` };
  }
  if (r.ok && !r.failed && r.notCopied)
    return { status: "warn", text: `${filesText(r.notCopied)} ${r.notCopied === 1 ? "has" : "have"} no copy: ${r.notCopied === 1 ? "its name differs" : "their names differ"} from another file's only in upper and lower case. Rename to have both copied.`, detail: `${read}, ${when}.` };
  if (r.ok && !r.failed) return { status: "ok", text: `${r.copies === 1 ? "The copy is" : `All ${r.copies} copies are`} whole (${read}), ${when}`, detail: "" };
  return { status: "error", text: `${r.failed} of ${copies(r.copies)} ${r.failed === 1 ? "has" : "have"} problems`, detail: `${read}, ${when}.` };
}

/** One kind of file problem in a copy: its count and the paths IDN lists (at most 50), with how many more there are. */
export interface FileList {
  label: string;
  count: number;
  paths: string[];
  more: number;
}

/** A copy of a report, in words: what it is, its state, and its file lists (only the kinds it has). */
export function verifyCopy(r: CloudVerifyResult): { title: string; status: Status; text: string; lists: FileList[] } {
  const title = `${r.machine} · ${jobName(r.job)}`;
  const list = (label: string, count: number, paths: string[]): FileList => ({ label, count, paths, more: Math.max(0, count - paths.length) });
  const lists = [list("Missing", r.missing, r.missingPaths), list("Different", r.mismatched, r.mismatchedPaths), list("Unreadable", r.unreadable, r.unreadablePaths), list("No copy (name taken by)", r.notCopied, r.notCopiedFiles.map((f) => (f.reason ? `${f.path} (${f.reason})` : f.path)))].filter((l) => l.count > 0 || l.paths.length > 0);
  if (r.error) return { title, status: "error", text: `Couldn't be checked: ${r.error}`, lists };
  if (r.ok && r.notCopied) return { title, status: "warn", text: `${filesText(r.notCopied)} not copied · ${filesText(r.checked)} read`, lists };
  if (r.ok) return { title, status: "ok", text: `Whole · ${filesText(r.checked)} read`, lists };
  const counts = [r.missing && `${r.missing} missing`, r.mismatched && `${r.mismatched} different`, r.unreadable && `${r.unreadable} unreadable`, r.notCopied && `${r.notCopied} not copied`].filter(Boolean).join(", ");
  return { title, status: "error", text: `${counts || "Not whole"} · ${filesText(r.checked)} read`, lists };
}

/** What "Test this copy" sends for a machine: its fingerprint, or (this server) its folder's name. */
export function verifyTarget(m: CloudMachine): string | null {
  return m.fingerprint || m.folder || null;
}
