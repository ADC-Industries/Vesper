// Site ▸ Cloud backup's logic (the server's `/site/cloud-backup`, admins only): the draft of the
// setting and the body it sends, the speed cap in Mbit/s (rclone's bytes a second on the wire),
// what is missing, and the status in plain words (each machine's jobs: last and next copy, the
// warnings, the "nothing to copy" note), the alerts (copies failing now, copies late) and the
// read-back check ("Test my backup": its progress and its report). Sign-ins are write-only: a
// draft never holds the one set; the remote is sent only when it was changed, with its sign-in.

import type {
  CloudBackup,
  CloudBackupPut,
  CloudBackupSettings,
  CloudJob,
  CloudMachine,
  CloudRemote,
  CloudRemoteKind,
  CloudRemoteSet,
  CloudVerifyReport,
  CloudVerifyResult,
  CloudVerifyRunning,
  SiteEvent,
} from "$protocol";

export type Where = Exclude<CloudRemoteKind, "none">;
export type Status = "ok" | "warn" | "error" | "off";

export const WHERE: { value: Where; label: string }[] = [
  { value: "drive", label: "Google Drive" },
  { value: "s3", label: "S3 storage" },
  { value: "folder", label: "Folder" },
  { value: "rclone", label: "Other (rclone)" },
];

/** rclone's names for S3 providers, the common ones first. */
export const S3_PROVIDERS: { value: string; label: string }[] = [
  { value: "AWS", label: "Amazon S3" },
  { value: "Backblaze", label: "Backblaze B2" },
  { value: "Wasabi", label: "Wasabi" },
  { value: "Cloudflare", label: "Cloudflare R2" },
  { value: "Minio", label: "MinIO" },
  { value: "Other", label: "Other S3-compatible" },
];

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
  where: Where;
  /** Folder: its full path. */
  path: string;
  s3: { provider: string; endpoint: string; region: string; bucket: string; accessKey: string; secretKey: string };
  /** Other: the rclone connection string (write-only). */
  connection: string;
  /** The folder in the remote everything goes under. */
  folder: string;
  fromHour: number;
  toHour: number;
  /** Mbit/s as typed ("" no cap). */
  speed: string;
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

/** The settings as a draft (no sign-in: the one set is never shown). */
export function draftOf(s: CloudBackupSettings): CloudDraft {
  const r = s.remote;
  const where: Where = r.kind === "none" ? "drive" : r.kind;
  return {
    on: s.on,
    where,
    path: r.kind === "folder" ? (r.path ?? "") : "",
    s3: {
      provider: r.provider ?? "AWS",
      endpoint: r.endpoint ?? "",
      region: r.region ?? "",
      bucket: r.bucket ?? "",
      accessKey: "",
      secretKey: "",
    },
    connection: "",
    folder: s.folder,
    fromHour: s.fromHour,
    toHour: s.toHour,
    speed: mbitOfLimit(s.limit),
    keepDays: s.keepDays,
    overdueDays: s.overdueDays,
    site: s.site,
    library: s.library,
    recordings: s.recordings,
    programSettings: s.programSettings,
    holdBackPercent: s.holdBackPercent,
  };
}

/** A first draft when nothing is set: 1:00–5:00, 30 days, late after 2 days, held back past
 *  50 %, everything but the programs' settings (they may hold stream keys). */
export function freshDraft(): CloudDraft {
  return draftOf({
    on: false,
    remote: { kind: "none", signInSet: false },
    folder: "Vesper backup",
    fromHour: 1,
    toHour: 5,
    limit: "",
    keepDays: 30,
    overdueDays: OVERDUE_DAYS_DEFAULT,
    site: true,
    library: true,
    recordings: true,
    programSettings: false,
    holdBackPercent: HOLD_BACK_DEFAULT,
  });
}

/** Mbit/s typed → rclone's cap (KiB a second, `2441K`); "" none; null when not a number. */
export function limitOfMbit(text: string): string | null {
  const t = text.trim().replace(",", ".");
  if (!t) return "";
  if (!/^\d+(\.\d+)?$/.test(t)) return null;
  const mbit = Number(t);
  if (!(mbit > 0)) return null;
  return `${Math.max(1, Math.round((mbit * 1_000_000) / 8 / 1024))}K`;
}

/** rclone's cap → Mbit/s for the field ("" none). */
export function mbitOfLimit(limit: string): string {
  const m = /^(\d+(?:\.\d+)?)([KMG]?)$/i.exec(limit.trim());
  if (!m) return "";
  const mult = { "": 1, K: 1024, M: 1024 ** 2, G: 1024 ** 3 }[(m[2] ?? "").toUpperCase() as "" | "K" | "M" | "G"];
  const mbit = (Number(m[1] ?? 0) * mult * 8) / 1_000_000;
  return String(Math.round(mbit * 10) / 10);
}

/** Whether the draft's remote differs from the one set (it is then sent, with its sign-in). */
export function remoteChanged(d: CloudDraft, s: CloudBackupSettings): boolean {
  const r = s.remote;
  if (d.where === "drive") return false; // Drive is set by signing in
  if (d.where !== r.kind) return true;
  if (d.where === "folder") return d.path.trim() !== (r.path ?? "");
  if (d.where === "s3")
    return (
      !!d.s3.accessKey.trim() ||
      !!d.s3.secretKey.trim() ||
      d.s3.bucket.trim() !== (r.bucket ?? "") ||
      d.s3.endpoint.trim() !== (r.endpoint ?? "") ||
      d.s3.region.trim() !== (r.region ?? "") ||
      d.s3.provider !== (r.provider ?? "AWS")
    );
  return !!d.connection.trim();
}

/** What is missing or wrong, by field. */
export function problems(d: CloudDraft, s: CloudBackupSettings): Record<string, string> {
  const p: Record<string, string> = {};
  const changedRemote = remoteChanged(d, s);
  if (d.where === "drive" && s.remote.kind !== "drive" && d.on) p.where = "Sign in to Google first.";
  if (d.where === "folder" && !d.path.trim()) p.path = "The folder's full path, e.g. /mnt/backup or \\\\nas\\backup.";
  if (d.where === "s3" && changedRemote) {
    if (!d.s3.bucket.trim()) p.bucket = "The bucket's name.";
    if (!d.s3.accessKey.trim()) p.accessKey = s.remote.kind === "s3" ? "Changing the S3 storage needs its keys again." : "The access key.";
    if (!d.s3.secretKey.trim()) p.secretKey = "The secret key.";
  }
  if (d.where === "rclone" && s.remote.kind !== "rclone" && !d.connection.trim()) p.connection = "The rclone connection string.";
  if (limitOfMbit(d.speed) === null) p.speed = "A number of Mbit/s, or empty for no cap.";
  if (!Number.isInteger(d.keepDays) || d.keepDays < 0 || d.keepDays > KEEP_DAYS_MAX) p.keepDays = `0 to ${KEEP_DAYS_MAX} days.`;
  if (!Number.isInteger(d.overdueDays) || d.overdueDays < 0 || d.overdueDays > OVERDUE_DAYS_MAX) p.overdueDays = `0 to ${OVERDUE_DAYS_MAX} days (0: don't warn).`;
  if (!Number.isInteger(d.holdBackPercent) || d.holdBackPercent < 0 || d.holdBackPercent > 100) p.holdBackPercent = "0 to 100 %.";
  if (d.on && !d.site && !d.library && !d.recordings && !d.programSettings) p.what = "Choose at least one thing to back up.";
  return p;
}

/** The `PUT` body: the whole setting, the remote only when changed. */
export function bodyOf(d: CloudDraft, s: CloudBackupSettings): CloudBackupPut {
  const body: CloudBackupPut = {
    on: d.on,
    folder: d.folder.trim(),
    fromHour: d.fromHour,
    toHour: d.toHour,
    limit: limitOfMbit(d.speed) ?? "",
    keepDays: d.keepDays,
    overdueDays: d.overdueDays,
    site: d.site,
    library: d.library,
    recordings: d.recordings,
    programSettings: d.programSettings,
    holdBackPercent: d.holdBackPercent,
  };
  if (remoteChanged(d, s)) {
    const r: CloudRemoteSet = { kind: d.where, path: "", provider: "", endpoint: "", region: "", bucket: "", accessKey: "", secretKey: "", connection: "" };
    if (d.where === "folder") r.path = d.path.trim();
    if (d.where === "s3") Object.assign(r, { provider: d.s3.provider, endpoint: d.s3.endpoint.trim(), region: d.s3.region.trim(), bucket: d.s3.bucket.trim(), accessKey: d.s3.accessKey.trim(), secretKey: d.s3.secretKey.trim() });
    if (d.where === "rclone") r.connection = d.connection.trim();
    body.remote = r;
  }
  return body;
}

/** Whether the draft differs from the settings. */
export function changed(d: CloudDraft, s: CloudBackupSettings): boolean {
  if (remoteChanged(d, s)) return true;
  if (d.where !== "drive" && d.where !== s.remote.kind) return true;
  const b = bodyOf(d, s);
  return (
    b.on !== s.on ||
    b.folder !== s.folder ||
    b.fromHour !== s.fromHour ||
    b.toHour !== s.toHour ||
    b.limit !== s.limit ||
    b.keepDays !== s.keepDays ||
    b.overdueDays !== s.overdueDays ||
    b.site !== s.site ||
    b.library !== s.library ||
    b.recordings !== s.recordings ||
    b.programSettings !== s.programSettings ||
    b.holdBackPercent !== s.holdBackPercent
  );
}

const two = (n: number) => String(n).padStart(2, "0");
export const hourText = (h: number) => `${two(h)}:00`;

/** The hours in words. */
export function hoursLine(from: number, to: number): string {
  return from === to ? "Any time of day" : `${hourText(from)}–${hourText(to)} (the server's time)`;
}

/** The remote set, in words. */
export function remoteLine(r: CloudRemote): string {
  switch (r.kind) {
    case "drive":
      return "Google Drive (signed in)";
    case "s3":
      return `S3 storage: ${r.bucket ?? "?"}${r.endpoint ? ` at ${r.endpoint}` : ""}${r.accessKey ? ` · key ${r.accessKey}` : ""}`;
    case "folder":
      return `Folder: ${r.path ?? "?"}`;
    case "rclone":
      return "Other (rclone connection string set)";
    default:
      return "Not set";
  }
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
  if (j.running) return "Copying now";
  if (j.retryAt) return `Tried again ${whenText(j.retryAt, nowMs)}`;
  if (!s.on) return "Off";
  return s.fromHour === s.toHour ? "Within the day" : `Next night from ${hourText(s.fromHour)}`;
}

/** A job's state in one line, with its dot: a copy failing now (red) or late (amber) first. */
export function jobLine(j: CloudJob, nowMs = Date.now()): { status: Status; text: string } {
  if (j.running) return { status: "ok", text: `Copying · ${j.files} files, ${bytesText(j.bytes)} so far` };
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
 *  remote's sign-in, so its keys should be changed. */
export function removedMachines(events: readonly Pick<SiteEvent, "name" | "machine" | "fingerprint">[]): string[] {
  const out: string[] = [];
  for (const e of events) {
    if (e.name !== "device_revoked") continue;
    const n = e.machine || (e.fingerprint ? e.fingerprint.slice(0, 12) : "A machine");
    if (!out.includes(n)) out.push(n);
  }
  return out;
}

/** What to do after a machine was removed, for the remote set. */
export function rotateAdvice(r: CloudRemote): string {
  switch (r.kind) {
    case "s3":
      return "Make a new access key for the S3 storage, set it here, then delete the old one.";
    case "drive":
      return "Sign in to Google again here, then remove the old access in your Google account's security settings.";
    case "rclone":
      return "Change the remote's password or keys and set the new connection string here.";
    default:
      return "Change the remote's keys.";
  }
}

/** The banner when this server can't open the remote's sign-in (a site backup restored onto
 *  another machine): set the remote again; until then only turning the backup off is taken. */
export function signInBanner(cb: CloudBackup | null): { title: string; detail: string } | null {
  if (!cb?.signInError) return null;
  const again = cb.settings.remote.kind === "drive" ? "Sign in to Google again" : "Set the storage and its keys again";
  return {
    title: "The backup can't sign in on this server",
    detail: `${again} below. Until then copies keep running on the other machines with the plan they hold, and "Back up now" and changes other than turning the backup off are refused. (${cb.signInError})`,
  };
}

/** The page's state at a glance: what to show at the top. */
export function overall(cb: CloudBackup | null): "missing" | "off" | "unset" | "on" {
  if (!cb) return "unset";
  if (!cb.program.installed) return "missing";
  if (cb.settings.remote.kind === "none") return "unset";
  return cb.settings.on ? "on" : "off";
}

/** Every warning of every job, with its machine (a file too large for the hours, a copy cut off). */
export function warnings(cb: CloudBackup | null): { machine: string; job: string; text: string }[] {
  if (!cb) return [];
  return cb.machines.flatMap((m) => m.jobs.filter((j) => j.warning).map((j) => ({ machine: m.name, job: jobName(j.name), text: j.warning ?? "" })));
}

/** The copies failing now and the ones late (a copy that is both counts as failing; one
 *  running now isn't counted until it ends), with their machine. */
export function alerts(cb: CloudBackup | null): { failing: { machine: string; job: string }[]; late: { machine: string; job: string }[] } {
  const failing: { machine: string; job: string }[] = [];
  const late: { machine: string; job: string }[] = [];
  for (const m of cb?.machines ?? [])
    for (const j of m.jobs) {
      if (j.running) continue;
      if (j.failing) failing.push({ machine: m.name, job: jobName(j.name) });
      else if (j.overdue) late.push({ machine: m.name, job: jobName(j.name) });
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

/** The Site page's tab gets a dot: red while a copy fails, amber while one is late. */
export function tabDot(cb: CloudBackup | null): "error" | "warn" | null {
  const { failing, late } = alerts(cb);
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
  const lists = [list("Missing", r.missing, r.missingPaths), list("Different", r.mismatched, r.mismatchedPaths), list("Unreadable", r.unreadable, r.unreadablePaths)].filter((l) => l.count > 0 || l.paths.length > 0);
  if (r.error) return { title, status: "error", text: `Couldn't be checked: ${r.error}`, lists };
  if (r.ok) return { title, status: "ok", text: `Whole · ${filesText(r.checked)} read`, lists };
  const counts = [r.missing && `${r.missing} missing`, r.mismatched && `${r.mismatched} different`, r.unreadable && `${r.unreadable} unreadable`].filter(Boolean).join(", ");
  return { title, status: "error", text: `${counts || "Not whole"} · ${filesText(r.checked)} read`, lists };
}

/** What "Test this copy" sends for a machine: its fingerprint, or (this server) its folder's name. */
export function verifyTarget(m: CloudMachine): string | null {
  return m.fingerprint || m.folder || null;
}

/** The Google sign-in's address looks like the one the browser ends on. */
export function pastedLooksRight(url: string): boolean {
  const u = url.trim();
  return /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?\/.*[?&]code=/.test(u);
}
