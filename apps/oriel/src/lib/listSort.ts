// How the library lists are sorted (plain TypeScript, unit tested). Owner, 2026-12-17: a
// library's songs, the themes, props, media and a bin's files, and the playlists of a playlist
// folder are sorted and searched by the operator; their order is never saved and never sent to
// the server (any order the server keeps for them is ignored here). A playlist's items and the
// sidebar keep their saved order and don't come through here.
//
// The operator's choice is remembered on this PC, one per list kind (`sortPrefKey`), and is
// left out of the preferences backup on purpose.

import { compareValues, type SortDir, type SortValue } from "@vesper/ui";
import type { MenuItem } from "./shell/menu";
import { compareTitles, shortTime } from "./pages/library/logic";

/** The lists that sort; each remembers its own choice. */
export type ListKind = "presentations" | "songs" | "themes" | "props" | "media" | "binItems" | "audioBin" | "playlists";
export const LIST_KINDS: readonly ListKind[] = ["presentations", "songs", "themes", "props", "media", "binItems", "audioBin", "playlists"];

/** What a field holds: it names the two directions ("A to Z", "Newest first"). */
type FieldType = "text" | "date" | "number" | "length" | "count";

export interface SortFieldDef {
  value: string;
  label: string;
  type: FieldType;
}

const NAME: SortFieldDef = { value: "name", label: "Name", type: "text" };
/** The server's times (`createdAt`, `modifiedAt`, `lastUsedAt`: when this server last showed it). */
const ADDED: SortFieldDef = { value: "added", label: "Date added", type: "date" };
const CHANGED: SortFieldDef = { value: "changed", label: "Date changed", type: "date" };
const LAST_USED: SortFieldDef = { value: "lastUsed", label: "Last used", type: "date" };

/** Each list's fields: only what the data Oriel gets for that list holds (a bin's items have
 * when they were added and last used, not a change time). */
export const SORT_FIELDS: Record<ListKind, readonly SortFieldDef[]> = {
  presentations: [NAME, ADDED, CHANGED, LAST_USED],
  songs: [
    NAME,
    { value: "author", label: "Author", type: "text" },
    { value: "year", label: "Year", type: "number" },
    { value: "shelf", label: "Shelf", type: "text" },
    ADDED,
    CHANGED,
    LAST_USED,
  ],
  themes: [NAME, { value: "slides", label: "Slides", type: "count" }, { value: "usedBy", label: "Used by", type: "count" }, ADDED, CHANGED],
  props: [NAME, ADDED, CHANGED],
  media: [NAME, { value: "length", label: "Length", type: "length" }, ADDED, CHANGED, LAST_USED],
  binItems: [NAME, { value: "kind", label: "Type", type: "text" }, { value: "length", label: "Length", type: "length" }, ADDED, LAST_USED],
  audioBin: [NAME, { value: "length", label: "Length", type: "length" }, ADDED, LAST_USED],
  playlists: [NAME, { value: "items", label: "Items", type: "count" }, ADDED, CHANGED, LAST_USED],
};

export interface ListSort {
  field: string;
  dir: SortDir;
}

export const DEFAULT_SORT: ListSort = { field: "name", dir: "asc" };

/** The words for each direction of a field type. */
const DIR_WORDS: Record<FieldType, Record<SortDir, string>> = {
  text: { asc: "A to Z", desc: "Z to A" },
  date: { asc: "Oldest first", desc: "Newest first" },
  number: { asc: "Lowest first", desc: "Highest first" },
  length: { asc: "Shortest first", desc: "Longest first" },
  count: { asc: "Fewest first", desc: "Most first" },
};

function fieldOf(kind: ListKind, field: string): SortFieldDef | undefined {
  return SORT_FIELDS[kind].find((f) => f.value === field);
}

/** The direction a field starts in when picked: dates (and last used) newest first, the rest
 * ascending. */
export function firstDir(kind: ListKind, field: string): SortDir {
  return fieldOf(kind, field)?.type === "date" ? "desc" : "asc";
}

/** The local preference key of a list kind's choice. */
export function sortPrefKey(kind: ListKind): string {
  return `listSort.${kind}`;
}

/** A remembered choice (`field:dir`); anything unknown or broken gives the default. */
export function readSort(kind: ListKind, raw: string | null | undefined): ListSort {
  const m = /^([A-Za-z]+):(asc|desc)$/.exec(raw ?? "");
  if (!m || !fieldOf(kind, m[1]!)) return { ...DEFAULT_SORT };
  return { field: m[1]!, dir: m[2] as SortDir };
}

export function writeSort(s: ListSort): string {
  return `${s.field}:${s.dir}`;
}

/** Picking a field: the same one flips its direction (a column header), another starts in its
 * own first direction. */
export function pickField(kind: ListKind, cur: ListSort, field: string): ListSort {
  if (!fieldOf(kind, field)) return cur;
  if (cur.field === field) return { field, dir: cur.dir === "asc" ? "desc" : "asc" };
  return { field, dir: firstDir(kind, field) };
}

/** "Name, A to Z": the control's tooltip and accessible name. */
export function sortLabel(kind: ListKind, s: ListSort): string {
  const f = fieldOf(kind, s.field) ?? NAME;
  return `${f.label}, ${DIR_WORDS[f.type][s.dir]}`;
}

/** The fields' values for one row (only `name` is needed; the others are read when sorted on). */
export type SortValues<T> = { name: (row: T) => string; id?: (row: T) => string } & Partial<Record<string, (row: T) => SortValue>>;

/**
 * The rows in the chosen order. Ties (and empty values, which go last in both directions) fall
 * back to the name A to Z, then the ID, so the order the server sent never shows through.
 */
export function sortList<T>(rows: readonly T[], s: ListSort, values: SortValues<T>): T[] {
  const sign = s.dir === "asc" ? 1 : -1;
  const name = values.name;
  const id = values.id;
  const key = s.field === "name" ? null : values[s.field];
  const byName = (a: T, b: T) => compareTitles(name(a), name(b)) || (id ? cmpId(id(a), id(b)) : 0);
  return rows
    .map((row) => ({ row, v: key ? key(row) : undefined }))
    .sort((x, y) => {
      if (!key) return byName(x.row, y.row) * sign;
      const ex = isEmpty(x.v);
      const ey = isEmpty(y.v);
      if (ex || ey) return ex === ey ? byName(x.row, y.row) : ex ? 1 : -1;
      return compareValues(x.v, y.v) * sign || byName(x.row, y.row);
    })
    .map((x) => x.row);
}

function isEmpty(v: SortValue): boolean {
  return v === null || v === undefined || v === "" || (typeof v === "number" && !Number.isFinite(v));
}

function cmpId(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

/** A row's server times (RFC 3339), as the lists get them. */
export interface RowTimes {
  added?: string | null;
  changed?: string | null;
  lastUsed?: string | null;
}

const TIME_WORDS = { added: "Added", changed: "Changed", lastUsed: "Last used" } as const;

/** What a row says while its list is sorted by a time ("Last used 13 Dec", "Not used yet"),
 * so the order can be read; null for the other sorts (and an unknown date). */
export function timeNote(s: ListSort, t: RowTimes, now = new Date()): string | null {
  if (!(s.field in TIME_WORDS)) return null;
  const f = s.field as keyof typeof TIME_WORDS;
  const v = t[f];
  if (!v) return f === "lastUsed" ? "Not used yet" : null;
  return `${TIME_WORDS[f]} ${shortTime(v, now)}`;
}

/** A bin's file as the bin lists sort it. */
export interface BinSortItem {
  id: string;
  name: string;
  kind?: string;
  duration?: number | null;
  /** Its asset (for "Last used" kept current between loads). */
  asset?: string | null;
  /** When it was put in the bin (`MediaBinItemInfo.addedAt`). */
  addedAt?: string | null;
  /** When this server last showed its asset live (`MediaBinItemInfo.lastUsedAt`). */
  lastUsedAt?: string | null;
}

/** "Last used" of an asset: the later of the server's time and this client's (`liveUses.at`). */
export type LastUsedOf = (asset: string, server: string | null | undefined) => string | undefined;

/** The times a bin's file shows and sorts by (`lastUsed` through `used`, when given). */
export function binTimes(i: BinSortItem, used?: LastUsedOf): RowTimes {
  return { added: i.addedAt, lastUsed: used && i.asset ? used(i.asset, i.lastUsedAt) : i.lastUsedAt };
}

/** A bin's files (`binItems`, `audioBin`): by name, type, length, date added or last used. What
 * the bin shows is also what Previous / Next step through. */
export function sortBinItems<T extends BinSortItem>(items: readonly T[], s: ListSort, used?: LastUsedOf): T[] {
  return sortList(items, s, {
    name: (i) => i.name,
    id: (i) => i.id,
    kind: (i) => i.kind,
    length: (i) => i.duration ?? undefined,
    added: (i) => timeValue(i.addedAt),
    lastUsed: (i) => timeValue(binTimes(i, used).lastUsed),
  });
}

/** An RFC 3339 time as a number for sorting (unknown: undefined, so it goes last). */
export function timeValue(t: string | null | undefined): number | undefined {
  const n = t ? Date.parse(t) : NaN;
  return Number.isFinite(n) ? n : undefined;
}

/** The sort menu: the fields (the chosen one checked), then the two directions in the chosen
 * field's words. `set` gets the new choice. */
export function sortMenu(kind: ListKind, cur: ListSort, set: (s: ListSort) => void): MenuItem[] {
  const fields = SORT_FIELDS[kind];
  const f = fieldOf(kind, cur.field) ?? NAME;
  const words = DIR_WORDS[f.type];
  return [
    { type: "header", label: "Sort by" },
    ...fields.map(
      (x): MenuItem => ({
        type: "item",
        id: `sort-${x.value}`,
        label: x.label,
        checked: x.value === f.value,
        run: () => set(x.value === f.value ? cur : { field: x.value, dir: firstDir(kind, x.value) }),
      }),
    ),
    { type: "separator" },
    ...(["asc", "desc"] as const).map(
      (d): MenuItem => ({ type: "item", id: `sort-${d}`, label: words[d], checked: cur.dir === d, run: () => set({ field: f.value, dir: d }) }),
    ),
  ];
}
