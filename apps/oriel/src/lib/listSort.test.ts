import { describe, expect, it } from "vitest";
import type { MenuItem } from "./shell/menu";
import {
  DEFAULT_SORT,
  LIST_KINDS,
  SORT_FIELDS,
  binTimes,
  firstDir,
  pickField,
  readSort,
  sortBinItems,
  sortLabel,
  sortList,
  sortMenu,
  sortPrefKey,
  timeNote,
  timeValue,
  writeSort,
  type LastUsedOf,
  type ListSort,
} from "./listSort";

interface Song {
  id: string;
  name: string;
  modifiedAt?: string;
  year?: number;
}

// The order a server might send (its own stored order): never what the list shows.
const songs: Song[] = [
  { id: "s3", name: "Willow Steps", modifiedAt: "2026-03-01T10:00:00Z", year: 2019 },
  { id: "s1", name: "amber Hill", modifiedAt: "2026-05-02T09:00:00Z" },
  { id: "s4", name: "“Copper Sky”", year: 2001 },
  { id: "s2", name: "Psalm 10", modifiedAt: "2026-01-15T08:30:00Z", year: 2019 },
  { id: "s5", name: "Psalm 9", modifiedAt: "2026-05-02T09:00:00Z", year: 1999 },
];
const values = { name: (s: Song) => s.name, id: (s: Song) => s.id, changed: (s: Song) => timeValue(s.modifiedAt), year: (s: Song) => s.year };
const names = (rows: Song[]) => rows.map((s) => s.name);

describe("sorting a library list", () => {
  it("sorts by name A to Z and Z to A (case, quotes and numbers as the Library table does)", () => {
    expect(names(sortList(songs, { field: "name", dir: "asc" }, values))).toEqual(["amber Hill", "“Copper Sky”", "Psalm 9", "Psalm 10", "Willow Steps"]);
    expect(names(sortList(songs, { field: "name", dir: "desc" }, values))).toEqual(["Willow Steps", "Psalm 10", "Psalm 9", "“Copper Sky”", "amber Hill"]);
  });

  it("sorts by date changed, unknown dates last either way and ties by name", () => {
    expect(names(sortList(songs, { field: "changed", dir: "desc" }, values))).toEqual(["amber Hill", "Psalm 9", "Willow Steps", "Psalm 10", "“Copper Sky”"]);
    expect(names(sortList(songs, { field: "changed", dir: "asc" }, values))).toEqual(["Psalm 10", "Willow Steps", "amber Hill", "Psalm 9", "“Copper Sky”"]);
  });

  it("sorts numbers numerically, empty values last and ties by name", () => {
    expect(names(sortList(songs, { field: "year", dir: "asc" }, values))).toEqual(["Psalm 9", "“Copper Sky”", "Psalm 10", "Willow Steps", "amber Hill"]);
    expect(names(sortList(songs, { field: "year", dir: "desc" }, values))).toEqual(["Psalm 10", "Willow Steps", "“Copper Sky”", "Psalm 9", "amber Hill"]);
  });

  it("never lets the server's order through: the same rows in any order sort the same", () => {
    const shuffled = [songs[4]!, songs[2]!, songs[0]!, songs[3]!, songs[1]!];
    for (const s of [{ field: "name", dir: "asc" }, { field: "changed", dir: "desc" }, { field: "year", dir: "asc" }] as ListSort[]) {
      expect(sortList(shuffled, s, values)).toEqual(sortList(songs, s, values));
    }
    // Same names: the ID decides, not the position.
    const twins = [
      { id: "b", name: "Lantern" },
      { id: "a", name: "Lantern" },
    ];
    expect(sortList(twins, DEFAULT_SORT, { name: (r) => r.name, id: (r) => r.id }).map((r) => r.id)).toEqual(["a", "b"]);
    expect(sortList([...twins].reverse(), DEFAULT_SORT, { name: (r) => r.name, id: (r) => r.id }).map((r) => r.id)).toEqual(["a", "b"]);
  });

  it("falls back to the name for a field the rows have no value for", () => {
    expect(names(sortList(songs, { field: "author", dir: "asc" }, values))).toEqual(names(sortList(songs, DEFAULT_SORT, values)));
  });

  it("doesn't change the list it is given", () => {
    const copy = [...songs];
    sortList(songs, { field: "name", dir: "asc" }, values);
    expect(songs).toEqual(copy);
  });

  it("sorts a bin's files by name, type or length", () => {
    const files = [
      { id: "f1", name: "Sunrise Loop", kind: "video", duration: 31.5 },
      { id: "f2", name: "Countdown Five", kind: "video", duration: 300 },
      { id: "f3", name: "Blue Fields", kind: "image", duration: null },
      { id: "f4", name: "Amber Pad", kind: "audio", duration: 92 },
    ];
    const by = (s: ListSort) => sortBinItems(files, s).map((f) => f.name);
    expect(by({ field: "name", dir: "asc" })).toEqual(["Amber Pad", "Blue Fields", "Countdown Five", "Sunrise Loop"]);
    expect(by({ field: "kind", dir: "asc" })).toEqual(["Amber Pad", "Blue Fields", "Countdown Five", "Sunrise Loop"]);
    expect(by({ field: "kind", dir: "desc" })).toEqual(["Countdown Five", "Sunrise Loop", "Blue Fields", "Amber Pad"]);
    expect(by({ field: "length", dir: "desc" })).toEqual(["Countdown Five", "Amber Pad", "Sunrise Loop", "Blue Fields"]);
    expect(by({ field: "length", dir: "asc" })).toEqual(["Sunrise Loop", "Amber Pad", "Countdown Five", "Blue Fields"]);
  });

  it("sorts a bin's files by date added and last used, this client's live uses included", () => {
    const files = [
      { id: "f1", name: "Sunrise Loop", asset: "a1", addedAt: "2026-12-01T10:00:00Z", lastUsedAt: "2026-12-10T10:00:00Z" },
      { id: "f2", name: "Countdown Five", asset: "a2", addedAt: "2026-11-01T10:00:00Z" },
      { id: "f3", name: "Blue Fields", asset: "a3", lastUsedAt: "2026-12-12T10:00:00Z" },
    ];
    const by = (s: ListSort, used?: LastUsedOf) => sortBinItems(files, s, used).map((f) => f.name);
    // Without a time: last in both directions.
    expect(by({ field: "added", dir: "desc" })).toEqual(["Sunrise Loop", "Countdown Five", "Blue Fields"]);
    expect(by({ field: "added", dir: "asc" })).toEqual(["Countdown Five", "Sunrise Loop", "Blue Fields"]);
    expect(by({ field: "lastUsed", dir: "desc" })).toEqual(["Blue Fields", "Sunrise Loop", "Countdown Five"]);
    // Countdown Five went live here just now.
    const used: LastUsedOf = (asset, server) => (asset === "a2" ? "2026-12-17T09:00:00Z" : (server ?? undefined));
    expect(by({ field: "lastUsed", dir: "desc" }, used)).toEqual(["Countdown Five", "Blue Fields", "Sunrise Loop"]);
    expect(binTimes(files[1]!, used)).toEqual({ added: "2026-11-01T10:00:00Z", lastUsed: "2026-12-17T09:00:00Z" });
    expect(binTimes(files[0]!)).toEqual({ added: "2026-12-01T10:00:00Z", lastUsed: "2026-12-10T10:00:00Z" });
  });

  it("says the time a row is sorted by, and nothing for the other sorts", () => {
    const now = new Date("2026-12-17T12:00:00Z");
    const t = { added: "2026-11-02T09:00:00Z", changed: null, lastUsed: null };
    expect(timeNote({ field: "added", dir: "desc" }, t, now)).toMatch(/^Added .+/);
    expect(timeNote({ field: "changed", dir: "desc" }, t, now)).toBeNull();
    expect(timeNote({ field: "lastUsed", dir: "desc" }, t, now)).toBe("Not used yet");
    expect(timeNote({ field: "lastUsed", dir: "desc" }, { lastUsed: "2026-12-13T10:00:00Z" }, now)).toMatch(/^Last used .+/);
    expect(timeNote({ field: "name", dir: "asc" }, t, now)).toBeNull();
  });

  it("reads a time, unknown or broken ones as undefined", () => {
    expect(timeValue("2026-05-02T09:00:00Z")).toBe(Date.UTC(2026, 4, 2, 9));
    expect(timeValue(undefined)).toBeUndefined();
    expect(timeValue("not a date")).toBeUndefined();
  });
});

describe("the operator's choice", () => {
  it("is remembered per list as field:dir, anything unknown giving name A to Z", () => {
    expect(sortPrefKey("binItems")).toBe("listSort.binItems");
    expect(readSort("presentations", writeSort({ field: "changed", dir: "desc" }))).toEqual({ field: "changed", dir: "desc" });
    expect(readSort("presentations", null)).toEqual(DEFAULT_SORT);
    expect(readSort("presentations", "changed:sideways")).toEqual(DEFAULT_SORT);
    // A field another list has, but not this one.
    expect(readSort("binItems", "changed:desc")).toEqual(DEFAULT_SORT);
    expect(readSort("media", "changed:desc")).toEqual({ field: "changed", dir: "desc" });
    expect(readSort("themes", "lastUsed:desc")).toEqual(DEFAULT_SORT);
    expect(readSort("playlists", "items:desc")).toEqual({ field: "items", dir: "desc" });
  });

  it("every list sorts by name, and only by fields it has", () => {
    for (const k of LIST_KINDS) {
      expect(SORT_FIELDS[k][0]!.value).toBe("name");
      expect(new Set(SORT_FIELDS[k].map((f) => f.value)).size).toBe(SORT_FIELDS[k].length);
    }
    // The server's times where it sends them; a bin's items have no change time.
    const has = (k: (typeof LIST_KINDS)[number]) => SORT_FIELDS[k].map((f) => f.value);
    for (const k of ["presentations", "songs", "playlists", "media"] as const) expect(has(k)).toEqual(expect.arrayContaining(["added", "changed", "lastUsed"]));
    for (const k of ["themes", "props"] as const) {
      expect(has(k)).toEqual(expect.arrayContaining(["added", "changed"]));
      expect(has(k)).not.toContain("lastUsed");
    }
    for (const k of ["binItems", "audioBin"] as const) {
      expect(has(k)).toEqual(expect.arrayContaining(["added", "lastUsed"]));
      expect(has(k)).not.toContain("changed");
    }
  });

  it("a header click flips the same field and starts another in its own direction", () => {
    const cur: ListSort = { field: "name", dir: "asc" };
    expect(pickField("songs", cur, "name")).toEqual({ field: "name", dir: "desc" });
    expect(pickField("songs", cur, "author")).toEqual({ field: "author", dir: "asc" });
    expect(pickField("songs", cur, "changed")).toEqual({ field: "changed", dir: "desc" });
    expect(pickField("songs", cur, "lastUsed")).toEqual({ field: "lastUsed", dir: "desc" });
    expect(pickField("binItems", cur, "changed")).toBe(cur);
    expect(firstDir("presentations", "changed")).toBe("desc");
    expect(firstDir("presentations", "name")).toBe("asc");
  });

  it("is named in the field's words", () => {
    expect(sortLabel("songs", { field: "lastUsed", dir: "desc" })).toBe("Last used, Newest first");
    expect(sortLabel("playlists", { field: "added", dir: "asc" })).toBe("Date added, Oldest first");
    expect(sortLabel("presentations", { field: "name", dir: "asc" })).toBe("Name, A to Z");
    expect(sortLabel("presentations", { field: "changed", dir: "desc" })).toBe("Date changed, Newest first");
    expect(sortLabel("binItems", { field: "length", dir: "asc" })).toBe("Length, Shortest first");
    expect(sortLabel("playlists", { field: "items", dir: "desc" })).toBe("Items, Most first");
  });

  it("the menu lists the fields, then the two directions, with the choice checked", () => {
    let got: ListSort | null = null;
    const items = sortMenu("presentations", { field: "changed", dir: "desc" }, (s) => (got = s));
    const shown = items.map((i) => (i.type === "item" ? `${i.checked ? "✓" : " "}${i.label}` : i.type === "header" ? `[${i.label}]` : "---"));
    expect(shown).toEqual(["[Sort by]", " Name", " Date added", "✓Date changed", " Last used", "---", " Oldest first", "✓Newest first"]);
    const run = (id: string) => (items.find((i) => i.type === "item" && i.id === id) as Extract<MenuItem, { type: "item" }>).run!();
    run("sort-name");
    expect(got).toEqual({ field: "name", dir: "asc" });
    run("sort-asc");
    expect(got).toEqual({ field: "changed", dir: "asc" });
    run("sort-changed");
    expect(got).toEqual({ field: "changed", dir: "desc" });
  });
});
