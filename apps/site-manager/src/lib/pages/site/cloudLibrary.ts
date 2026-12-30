// The media library in the cloud (Cloud backup's card): its draft, and its status in words.
// Plain functions, unit tested (cloudLibrary.test.ts).

import type { CloudLibrary, CloudLibraryFiles, CloudLibraryMoving, CloudLibraryPut } from "$protocol";
import type { Status } from "@vesper/ui";
import { formatBytes, plural } from "../../format";

/** The least disk space to keep free, in GB (the server's CLOUD_LIBRARY_FREE_GB). */
export const FREE_MIN = 5;
export const FREE_MAX = 100_000;
const FREE_DEFAULT = 50;

export interface LibraryDraft {
  on: boolean;
  location: string;
  keepFreeGb: number;
  recordings: boolean;
}

export function draftOfLibrary(c: CloudLibrary): LibraryDraft {
  return { on: c.state === "on", location: c.location, keepFreeGb: c.keepFreeGb || FREE_DEFAULT, recordings: c.recordings };
}

export const libraryBody = (d: LibraryDraft): CloudLibraryPut => ({ ...d });

/** Whether `d` differs from what the server has (switched off, the rest doesn't count). */
export function libraryChanged(d: LibraryDraft, c: CloudLibrary): boolean {
  const had = draftOfLibrary(c);
  if (d.on !== had.on) return true;
  return d.on && (d.location !== had.location || d.keepFreeGb !== had.keepFreeGb || d.recordings !== had.recordings);
}

export function libraryProblems(d: LibraryDraft): { location?: string; keepFreeGb?: string } {
  if (!d.on) return {};
  const out: { location?: string; keepFreeGb?: string } = {};
  if (!d.location) out.location = "Choose where the files go. Add storage above first if there is none.";
  if (!Number.isInteger(d.keepFreeGb) || d.keepFreeGb < FREE_MIN || d.keepFreeGb > FREE_MAX) out.keepFreeGb = `At least ${FREE_MIN} GB.`;
  return out;
}

/** The files are somewhere in the storage chosen: it can't be another one now. */
export const placeFixed = (c: CloudLibrary): boolean => c.state !== "off" && (c.both.items > 0 || c.cloud.items > 0);

export function libraryLine(c: CloudLibrary): { status: Status; text: string } {
  switch (c.state) {
    case "off":
      return { status: "off", text: "Off" };
    case "on":
      return c.problems.length ? { status: "warn", text: "On, with a problem" } : { status: "ok", text: "On" };
    case "bringingBack":
      return { status: c.problems.length ? "warn" : "ok", text: "Turning off: the files are coming back" };
    case "copiesLeft":
      return { status: "off", text: "Off. The copies in the cloud are still there" };
    default:
      return { status: "ok", text: "Deleting the copies in the cloud" };
  }
}

/** "412 files, 38 GB". */
export const filesText = (f: CloudLibraryFiles): string => (f.items ? `${plural(f.items, "file")}, ${formatBytes(f.bytes)}` : "None");

/** "“Walk in.mp4”, 40%, then 3 more" (null: nothing on its way). */
export function movingText(m: CloudLibraryMoving): string | null {
  const more = m.waiting;
  if (!m.name) return more ? `${plural(more, "file")} waiting` : null;
  const part = m.total > 0 ? `, ${Math.min(99, Math.floor((100 * m.done) / m.total))}%` : "";
  return `“${m.name}”${part}${more ? `, then ${more} more` : ""}`;
}
