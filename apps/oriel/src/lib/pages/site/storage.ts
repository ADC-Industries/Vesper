// Storage locations' logic (the server's `/site/storage`, admins only): the draft of a new or
// changed location and the body it sends, the speed cap in Mbit/s (rclone's bytes a second on the
// wire), what is missing, each location in words and its state, and the hold on transfers during
// a service. Sign-ins are write-only: a draft never holds the one set, and one left empty stays.

import type { SiteStorage, StorageAdd, StorageChange, StorageHold, StorageKind, StorageLocation, StorageRemote, StorageRemoteSet } from "$protocol";
import { bytesText, whenText, type Status } from "./cloudBackup";

export const KINDS: { value: StorageKind; label: string }[] = [
  { value: "drive", label: "Google Drive" },
  { value: "s3", label: "S3 storage" },
  { value: "smb", label: "Network share" },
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

export const NAME_MAX = 80;

export interface LocationDraft {
  /** The location changed; null: a new one. */
  id: string | null;
  name: string;
  /** Mbit/s as typed ("" no cap). */
  speed: string;
  remote: StorageRemoteSet;
  /** The files were moved to the new place, or may stay behind (asked when it is in use). */
  moved: boolean;
}

const emptyRemote = (kind: StorageKind): StorageRemoteSet => ({ kind, path: "", provider: "AWS", endpoint: "", region: "", bucket: "", accessKey: "", secretKey: "", host: "", share: "", user: "", password: "", domain: "", connection: "" });

export const newDraft = (): LocationDraft => ({ id: null, name: "", speed: "", remote: emptyRemote("drive"), moved: false });

/** A location as a draft (no sign-in: the one set is never shown). */
export function draftOfLocation(l: StorageLocation): LocationDraft {
  const r = l.remote;
  return {
    id: l.id,
    name: l.name,
    speed: mbitOfLimit(l.limit),
    remote: {
      ...emptyRemote(r.kind),
      path: r.path ?? "",
      provider: r.provider ?? "Other",
      endpoint: r.endpoint ?? "",
      region: r.region ?? "",
      bucket: r.bucket ?? "",
      host: r.host ?? "",
      share: r.share ?? "",
      user: r.user ?? "",
      domain: r.domain ?? "",
    },
    moved: false,
  };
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

const PLACE: Partial<Record<StorageKind, (keyof StorageRemoteSet & keyof StorageRemote)[]>> = {
  s3: ["provider", "endpoint", "region", "bucket", "path"],
  smb: ["host", "share", "user", "domain", "path"],
  folder: ["path"],
};

/** Whether the draft's place or sign-in differs from the location's (it is then sent). */
export function remoteChanged(d: LocationDraft, l: StorageLocation | null): boolean {
  const r = d.remote;
  if (r.kind === "drive") return false; // Drive is set by signing in
  if (!l || r.kind !== l.remote.kind) return true;
  if (r.accessKey.trim() || r.secretKey.trim() || r.password || r.connection.trim()) return true;
  const was = draftOfLocation(l).remote;
  return (PLACE[r.kind] ?? []).some((k) => String(r[k]).trim() !== was[k]);
}

/** Whether the sign-in must be typed: a new place, or another server for the one set. */
export function signInNeeded(d: LocationDraft, l: StorageLocation | null): boolean {
  const r = d.remote;
  if (!l || l.remote.kind !== r.kind || !l.remote.signInSet) return true;
  if (r.kind === "s3") return r.endpoint.trim() !== (l.remote.endpoint ?? "");
  if (r.kind === "smb") return r.host.trim() !== (l.remote.host ?? "");
  return false;
}

/** What is missing or wrong, by field. */
export function locationProblems(d: LocationDraft, l: StorageLocation | null, all: readonly StorageLocation[]): Record<string, string> {
  const p: Record<string, string> = {};
  const r = d.remote;
  const name = d.name.trim();
  if (!name) p.name = "A name to know it by, e.g. Church Google Drive.";
  else if ([...name].length > NAME_MAX) p.name = `At most ${NAME_MAX} characters.`;
  else if (all.some((o) => o.id !== d.id && o.name.toLowerCase() === name.toLowerCase())) p.name = "Another location has this name.";
  if (limitOfMbit(d.speed) === null) p.speed = "A number of Mbit/s, or empty for no cap.";
  const typed = signInNeeded(d, l);
  if (r.kind === "folder" && !r.path.trim()) p.path = "The folder's full path, e.g. /mnt/backup or D:\\Backup.";
  if (r.kind === "s3") {
    if (!r.bucket.trim()) p.bucket = "The bucket's name.";
    const one = !!r.accessKey.trim() !== !!r.secretKey.trim();
    if ((typed || one) && !r.accessKey.trim()) p.accessKey = l ? "Needed again for this change." : "The access key.";
    if ((typed || one) && !r.secretKey.trim()) p.secretKey = l ? "Needed again for this change." : "The secret key.";
  }
  if (r.kind === "smb") {
    if (!r.host.trim()) p.host = "The NAS's or PC's name or address.";
    if (!r.share.trim()) p.share = "The share's name.";
    if (typed && r.user.trim() && !r.password) p.password = l ? "Needed again for this change." : "The user's password.";
  }
  if (r.kind === "rclone" && typed && !r.connection.trim()) p.connection = "The rclone connection string.";
  return p;
}

const trimmed = (r: StorageRemoteSet): StorageRemoteSet => Object.fromEntries(Object.entries(r).map(([k, v]) => [k, k === "password" ? v : v.trim()])) as unknown as StorageRemoteSet;

/** The body for a new location. */
export const addBody = (d: LocationDraft): StorageAdd => ({ name: d.name.trim(), remote: trimmed(d.remote), limit: limitOfMbit(d.speed) ?? "" });

/** The body for a changed one: only what changed. */
export function changeBody(d: LocationDraft, l: StorageLocation): StorageChange {
  const b: StorageChange = { moved: d.moved };
  if (d.name.trim() !== l.name) b.name = d.name.trim();
  if (d.speed.trim() !== mbitOfLimit(l.limit)) b.limit = limitOfMbit(d.speed) ?? "";
  if (remoteChanged(d, l)) b.remote = trimmed(d.remote);
  return b;
}

export const locationChanged = (d: LocationDraft, l: StorageLocation): boolean => Object.keys(changeBody(d, l)).length > 1;

/** Whether files go to another place after the change (something uses it: say what of the old ones). */
export function placeChanged(d: LocationDraft, l: StorageLocation): boolean {
  if (d.remote.kind === "drive") return false;
  if (d.remote.kind !== l.remote.kind || !!d.remote.connection.trim()) return true;
  const was = draftOfLocation(l).remote;
  return (["endpoint", "bucket", "host", "share", "path"] as const).some((k) => d.remote[k].trim() !== was[k]);
}

/** Where a location is, in words. */
export function remoteLine(r: StorageRemote): string {
  const folder = r.path ? `, folder “${r.path}”` : "";
  switch (r.kind) {
    case "drive":
      return `Google Drive${folder}`;
    case "s3":
      return `S3 storage: ${r.bucket ?? "?"}${r.endpoint ? ` at ${r.endpoint}` : ""}${folder}${r.accessKey ? ` · key ${r.accessKey}` : ""}`;
    case "smb":
      return `Network share: \\\\${r.host ?? "?"}\\${r.share ?? "?"}${folder}${r.user ? ` · as ${r.user}` : ""}`;
    case "folder":
      return `Folder on the server: ${r.path ?? "?"}`;
    default:
      return "Other (rclone connection string)";
  }
}

/** How a location does, in one line. */
export function stateLine(l: StorageLocation, nowMs = Date.now()): { status: Status; text: string } {
  const why = l.error ? `: ${l.error}` : "";
  switch (l.state) {
    case "ok":
      return { status: "ok", text: `Works${l.lastOk ? ` · last used ${whenText(l.lastOk, nowMs)}` : ""}${l.free != null ? ` · ${bytesText(l.free)} free` : ""}` };
    case "failing":
      return { status: "error", text: `Doesn't work now${why}` };
    case "notMounted":
      return { status: "error", text: `Its share isn't mounted${why}` };
    case "notThere":
      return { status: "error", text: `It isn't there${why}` };
    case "refused":
      return { status: "error", text: `The sign-in was refused${why}` };
    default:
      return { status: "off", text: "Not used yet: test it" };
  }
}

/** What to do about the sign-in after a machine was removed. */
export function rotateAdvice(kind: StorageKind): string {
  switch (kind) {
    case "s3":
      return "Make a new access key for the S3 storage, set it in the location, then delete the old one.";
    case "drive":
      return "Sign in to Google again in the location, then remove the old access in your Google account's security settings.";
    case "smb":
      return "Change the share user's password and set the new one in the location.";
    default:
      return "Change the storage's password or keys and set the new ones in the location.";
  }
}

export const locationOf = (s: SiteStorage | null, id: string): StorageLocation | null => s?.locations.find((l) => l.id === id) ?? null;

/** The hold in words; null when files move as usual. */
export function holdLine(h: StorageHold, nowMs = Date.now()): string | null {
  if (h.mode === "normal") return null;
  if (h.auto) return "Uploads and downloads are paused while a service is on. They go on after it";
  const until = h.liftsAt ? ` until ${new Date(h.liftsAt * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}${h.liftsAt * 1000 - nowMs > 20 * 3_600_000 ? " tomorrow or later" : ""}` : "";
  return h.mode === "paused" ? `Uploads and downloads are paused${until}` : `Uploads and downloads are held to ${mbitOfLimit(h.limit ?? "")} Mbit/s${until}`;
}

/** The Google sign-in's address looks like the one the browser ends on. */
export function pastedLooksRight(url: string): boolean {
  const u = url.trim();
  return /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?\/.*[?&]code=/.test(u);
}
