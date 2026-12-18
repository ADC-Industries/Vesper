// Campuses (sharing media between campuses) and "media ready": the words Settings ▸ Campuses and
// the playlist's mark show, from the Codex's answers. Plain functions, unit tested.

import type { BoxReadiness, CollectionSharing, KeepFiles, LibrarySharingSettings, MediaReadiness, SharedCollectionStatus, SharingMode } from "$protocol";

/** The largest sync size limit the library takes (MB). */
export const SYNC_MAX_MB_MOST = 1048576;

/** The size limit in words ("1 GB", "no limit"). */
export function limitText(mb: number): string {
  if (!mb) return "no limit";
  if (mb >= 1024 && mb % 1024 === 0) return `${mb / 1024} GB`;
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)} GB`;
  return `${mb} MB`;
}

/** A typed size limit (MB): a whole number from 0 to the most, else `null` (left as it was). */
export function parseLimit(v: string): number | null {
  const t = v.trim();
  if (!/^\d+$/.test(t)) return null;
  const n = Number(t);
  return n <= SYNC_MAX_MB_MOST ? n : null;
}

/** The sharing modes as a person picks them. */
export const MODE_CHOICES: { value: SharingMode; label: string }[] = [
  { value: "notShared", label: "Not shared" },
  { value: "publish", label: "Publish to other campuses" },
  { value: "take", label: "Take from another campus" },
  { value: "both", label: "Share both ways" },
];

export const KEEP_CHOICES: { value: KeepFiles; label: string }[] = [
  { value: "all", label: "Keep every file here" },
  { value: "pinnedOrUsed", label: "Keep only what is kept ready or used" },
];

export function modeLabel(m: SharingMode): string {
  return MODE_CHOICES.find((c) => c.value === m)?.label ?? m;
}

/** A collection's entry in the settings (the defaults when it has none). */
export function entryOf(s: LibrarySharingSettings, collection: string): CollectionSharing {
  return s.collections.find((c) => c.collection === collection) ?? { collection, mode: "notShared", keepReady: true };
}

/** How a collection's playlists are shared: their own set and switch, apart from its songs and
 *  media (left out: not shared). */
export function playlistsMode(e: CollectionSharing): SharingMode {
  return e.playlists ?? "notShared";
}

/** An entry as the server keeps it: the playlists' switch left out while it is "not shared". */
function normEntry(e: CollectionSharing): CollectionSharing {
  const { playlists, ...rest } = e;
  return playlists && playlists !== "notShared" ? { ...rest, playlists } : rest;
}

/** Whether an entry says anything but the defaults. */
function isDefault(e: CollectionSharing): boolean {
  return e.mode === "notShared" && e.keepReady && playlistsMode(e) === "notShared";
}

/** The settings with one collection's entry changed (defaults left out, as the server keeps them). */
export function withEntry(s: LibrarySharingSettings, e: CollectionSharing): LibrarySharingSettings {
  const rest = s.collections.filter((c) => c.collection !== e.collection);
  return { ...s, collections: isDefault(e) ? rest : [...rest, normEntry(e)] };
}

/** Whether two settings say the same (collections in any order). */
export function sameSharing(a: LibrarySharingSettings, b: LibrarySharingSettings): boolean {
  const norm = (s: LibrarySharingSettings) =>
    JSON.stringify({
      enabled: s.enabled,
      acceptDeletesEverywhere: s.acceptDeletesEverywhere,
      place: s.place.kind === "folder" ? { kind: "folder", path: s.place.path.trim() } : { kind: "none" },
      campusName: s.campusName.trim(),
      keepFiles: s.keepFiles,
      syncMaxMb: s.syncMaxMb,
      collections: s.collections
        .filter((c) => !isDefault(c))
        .map(normEntry)
        .sort((x, y) => x.collection.localeCompare(y.collection)),
    });
  return norm(a) === norm(b);
}

/** A collection's status rows: its own set's, and its playlists' set's (`playlists: true`),
 *  which belongs to the collection's row, not a collection of its own. */
export function statusOf(shared: readonly SharedCollectionStatus[], collection: string): { own: SharedCollectionStatus | null; playlists: SharedCollectionStatus | null } {
  const rows = shared.filter((s) => s.collection === collection);
  return { own: rows.find((s) => !s.playlists) ?? null, playlists: rows.find((s) => !!s.playlists) ?? null };
}

/** One shared collection's state in a line ("2 waiting · 1 needs a choice · with North"). */
export function sharedLine(s: SharedCollectionStatus): string {
  const parts: string[] = [];
  parts.push(s.waiting ? `${s.waiting} file${s.waiting === 1 ? "" : "s"} on the way` : "up to date");
  if (s.needsChoice) parts.push(`${s.needsChoice} need${s.needsChoice === 1 ? "s" : ""} a choice`);
  if (s.failed) parts.push(`${s.failed} failed`);
  if (s.campuses.length) parts.push(`with ${s.campuses.join(", ")}`);
  return parts.join(" · ");
}

/** Who shares a collection another campus offers ("from 2 campuses"): the shared place says how
 *  many campuses share it, not which (their names show once it is taken). */
export function offeredBy(campuses: number): string {
  if (campuses <= 0) return "";
  return campuses === 1 ? "from another campus" : `from ${campuses} campuses`;
}

/** Items of a box not ready (any state but here). */
export function notReady(b: BoxReadiness, items: number): number {
  return Math.max(0, items - b.local);
}

/** The box with the most items not ready, if any isn't ready. */
export function worstBox(r: MediaReadiness): BoxReadiness | null {
  let worst: BoxReadiness | null = null;
  for (const b of r.boxes) {
    if (notReady(b, r.items) > 0 && (!worst || notReady(b, r.items) > notReady(worst, r.items))) worst = b;
  }
  return worst;
}

/** The playlist's mark: "Media ready" or "3 of 40 not on Lobby box yet", and the count the narrow
 *  playlist header shows beside its icon (`null`: no media). */
export function readyMark(r: MediaReadiness): { ready: boolean; text: string; count: number } | null {
  if (!r.items) return null;
  const w = worstBox(r);
  if (!w) return { ready: true, text: r.boxes.length > 1 ? "Media ready on every box" : "Media ready", count: 0 };
  const n = notReady(w, r.items);
  return { ready: false, text: `${n} of ${r.items} not on ${w.name} yet`, count: n };
}

/** Bytes in plain words. */
export function bytesText(n: number): string {
  if (n < 1024 * 1024) return `${Math.max(0, Math.round(n / 1024))} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(n < 10 * 1024 ** 2 ? 1 : 0)} MB`;
  return `${(n / 1024 ** 3).toFixed(1)} GB`;
}

/** One box's state for the items asked about ("38 of 40 here · 1 copying (45 %) · 1 failed"). */
export function boxLine(b: BoxReadiness, items: number): string {
  const parts = [`${b.local} of ${items} here`];
  if (b.fetching) {
    const pct = b.fetchingTotal ? ` (${Math.round((b.fetchingDone / b.fetchingTotal) * 100)} %)` : "";
    parts.push(`${b.fetching} copying${pct}`);
  }
  if (b.notLocal) parts.push(`${b.notLocal} not here${b.tooBig ? ` (${b.tooBig} fetch on request)` : ""}`);
  if (b.failed.length) parts.push(`${b.failed.length} failed`);
  if (b.needsChoice) parts.push(`${b.needsChoice} need${b.needsChoice === 1 ? "s" : ""} a choice`);
  return parts.join(" · ");
}

/** A box's space in a line ("12 kept ready · 3.2 GB of 32.0 GB" / "120 GB free"). */
export function spaceLine(b: BoxReadiness): string {
  const parts: string[] = [];
  if (b.pinned) parts.push(`${b.pinned} kept ready`);
  if (b.capBytes) parts.push(`${bytesText(b.bytesUsed)} of ${bytesText(b.capBytes)}`);
  else if (b.freeBytes) parts.push(`${bytesText(b.freeBytes)} free`);
  return parts.join(" · ");
}
