// The media library's items as Oriel shows them (Beta65 library, lane LIB-UI): an item's state
// as a badge in plain words, the conflict a change of an item meets when someone changed it
// elsewhere meanwhile, the versions an overwrite kept, and the Duplicates screen's choices.
// Plain functions, unit tested (libraryItems.test.ts).

import type { CollectionMedia, DuplicateCopy, DuplicateGroup, LibraryConflict, LibraryVersion, MergeDuplicates, MergeReport } from "$protocol";
import { ApiRequestError } from "@vesper/client";

/** A media file's state as a badge: its words, a longer line, whether it warns, whether it opens the choice prompt. */
export interface ItemBadge {
  text: string;
  long: string;
  warn: boolean;
  /** "Needs a choice": a click opens the conflict prompt. */
  choice: boolean;
  /** Listed, its file elsewhere: "Fetch now" and "Pin" are offered (on the Codex box). */
  fetch?: boolean;
}

/** The badge of a media file of a collection (`null`: here and fine). */
export function itemBadge(m: Pick<CollectionMedia, "availability" | "library">): ItemBadge | null {
  const s = m.library?.state;
  if (s === "needsChoice") return { text: "Needs a choice", long: "Changed at two places of the media library: choose which to keep.", warn: true, choice: true };
  if (s === "notLocal" && m.library?.tooBig) {
    const size = m.library.size ? ` · ${sizeText(m.library.size)}` : "";
    return {
      text: `Fetch on request${size}`,
      long: "Bigger than the campuses' size limit: another campus has its file, and it is copied here only when someone fetches or pins it (never while it plays).",
      warn: true,
      choice: false,
      fetch: true,
    };
  }
  if (s === "notLocal") return { text: "Not on this box", long: "The media library lists it; its file is at another place and isn't fetched while it plays.", warn: true, choice: false, fetch: true };
  if (s === "fetching" || s === "waiting" || s === "failed" || m.availability === "copying")
    return { text: "Fetching", long: s === "failed" ? "Copying it to this box failed; it is tried again." : "Being copied to this box.", warn: false, choice: false };
  if (m.availability === "missing" || s === "missing") return { text: "File missing", long: "Its file can't be found.", warn: true, choice: false };
  return null;
}

/** The `409` of a change of a library item someone changed elsewhere meanwhile (`null`: another error). */
export function libraryConflictOf(e: unknown): LibraryConflict | null {
  if (!(e instanceof ApiRequestError) || e.status !== 409) return null;
  const c = e.current as Partial<LibraryConflict> | null | undefined;
  return c && typeof c === "object" && typeof c.item === "string" && c.theirs && typeof c.theirs === "object" ? (c as LibraryConflict) : null;
}

/** Vesper's data on a library item (the Codex's `FileData`), as far as Oriel shows it. */
interface FileData {
  relink?: { name?: string; path?: string };
  trimIn?: number;
  trimOut?: number;
  gainDb?: number;
  posterAt?: number;
}

function fileData(v: unknown): FileData {
  return v && typeof v === "object" ? (v as FileData) : {};
}

function seconds(s: number | undefined): string {
  if (s === undefined) return "none";
  const m = Math.floor(s / 60);
  const r = s - m * 60;
  return `${m}:${r.toFixed(1).padStart(4, "0")}`;
}

/** A trim in words ("0:02.0–0:14.0", "from 0:02.0", "none"). */
function trimText(a: number | undefined, b: number | undefined): string {
  if (a === undefined && b === undefined) return "none";
  if (b === undefined) return `from ${seconds(a)}`;
  if (a === undefined) return `to ${seconds(b)}`;
  return `${seconds(a)}–${seconds(b)}`;
}

/** What a version of Vesper's data on an item says, one short line ("name “Intro”, trim 0:02.0–0:10.0"). */
export function dataSummary(v: unknown): string {
  const d = fileData(v);
  const parts: string[] = [];
  if (d.relink?.name) parts.push(`name “${d.relink.name}”`);
  if (d.trimIn !== undefined || d.trimOut !== undefined) parts.push(`trim ${trimText(d.trimIn, d.trimOut)}`);
  if (d.gainDb !== undefined) parts.push(`level ${d.gainDb > 0 ? "+" : ""}${d.gainDb} dB`);
  if (d.posterAt !== undefined) parts.push(`poster at ${seconds(d.posterAt)}`);
  return parts.length ? parts.join(", ") : "no settings";
}

/** What changed elsewhere, in lines: each setting where theirs and mine differ, and the item's title. */
export function conflictLines(c: LibraryConflict): string[] {
  const t = fileData(c.theirsData);
  const m = fileData(c.mine);
  const lines: string[] = [];
  // (A restore sends no data of its own: what the item has now.)
  if (c.mine === null || c.mine === undefined) return [`Now: ${dataSummary(c.theirsData)}`];
  if ((t.relink?.name ?? "") !== (m.relink?.name ?? "")) lines.push(`Name: theirs “${t.relink?.name ?? ""}”, yours “${m.relink?.name ?? ""}”`);
  if (t.trimIn !== m.trimIn || t.trimOut !== m.trimOut) lines.push(`Trim: theirs ${trimText(t.trimIn, t.trimOut)}, yours ${trimText(m.trimIn, m.trimOut)}`);
  if (t.gainDb !== m.gainDb) lines.push(`Level: theirs ${t.gainDb ?? 0} dB, yours ${m.gainDb ?? 0} dB`);
  if (t.posterAt !== m.posterAt) lines.push(`Poster frame: theirs ${seconds(t.posterAt)}, yours ${seconds(m.posterAt)}`);
  if (!lines.length) lines.push(`Its details changed elsewhere (now “${c.theirs.title || c.theirs.path}”).`);
  return lines;
}

/** A version an overwrite kept, as one line: when, by whom, what it had. */
export function versionLine(v: LibraryVersion, now = Date.now()): { when: string; by: string; what: string } {
  const ago = Math.max(0, Math.round(now / 1000 - v.at));
  const when = ago < 60 ? "just now" : ago < 3600 ? `${Math.round(ago / 60)} min ago` : ago < 86400 ? `${Math.round(ago / 3600)} h ago` : `${Math.round(ago / 86400)} days ago`;
  const was = v.was && typeof v.was === "object" ? (v.was as { data?: Record<string, unknown> }) : {};
  return { when, by: v.by || "this box", what: dataSummary(was.data?.["vesper-codex"]) };
}

// ---- duplicates

/** The copy to keep in a group: the person's pick, else the library's suggestion, else the first copy. */
export function keeperOf(g: DuplicateGroup, picked: string | undefined): string {
  if (picked && g.copies.some((c) => c.id === picked)) return picked;
  return g.suggest ?? g.copies[0]?.id ?? "";
}

/** The merge of a group keeping `keep`: every other copy the library may change goes. */
export function mergeBody(g: DuplicateGroup, keep: string): MergeDuplicates | null {
  const drop = g.copies.filter((c) => c.id !== keep && c.writable).map((c) => c.id);
  return keep && drop.length ? { keep, drop } : null;
}

/** Where a copy is used, in words ("Main: Stills, Welcome · Chapel"; "Not used by Vesper"). */
export function usesText(c: DuplicateCopy): string {
  if (!c.uses.length) return c.holders.length ? `In use by ${c.holders.filter((h) => h !== "vesper-codex").join(", ") || "Vesper"}` : "Not used by Vesper";
  return c.uses.map((u) => (u.bins.length ? `${u.name}: ${u.bins.join(", ")}` : u.name)).join(" · ");
}

/** "Still looking at 3 files" while the library hashes; null when it's done. */
export function stillLooking(unhashed: number): string | null {
  return unhashed > 0 ? `Still looking at ${unhashed} ${unhashed === 1 ? "file" : "files"}: copies among them show up once they're read.` : null;
}

/** A merge's answer as a line for its group. */
export function mergeLine(r: MergeReport): string {
  const parts: string[] = [];
  if (r.merged.length) parts.push(`${r.merged.length === 1 ? "1 copy" : `${r.merged.length} copies`} merged`);
  if (r.refused.length) parts.push(`${r.refused.length === 1 ? "1 copy" : `${r.refused.length} copies`} left as they are`);
  return parts.join(", ") || "Nothing to merge";
}

/** Bytes in plain words. */
export function sizeText(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 ** 2) return `${(n / 1024).toFixed(0)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}
