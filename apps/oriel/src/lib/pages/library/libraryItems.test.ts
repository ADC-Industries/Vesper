import { describe, expect, it } from "vitest";
import type { DuplicateCopy, DuplicateGroup, LibraryConflict, LibraryVersion } from "$protocol";
import { ApiRequestError } from "@vesper/client";
import { conflictLines, dataSummary, itemBadge, keeperOf, libraryConflictOf, mergeBody, mergeLine, sizeText, stillLooking, usesText, versionLine } from "./libraryItems";

const copy = (id: string, over: Partial<DuplicateCopy> = {}): DuplicateCopy => ({
  id,
  path: `Folder/${id}.jpg`,
  kind: "picture",
  size: 10,
  added: 0,
  used: 0,
  holders: [],
  writable: true,
  uses: [],
  ...over,
});

const group = (copies: DuplicateCopy[], suggest?: string): DuplicateGroup => ({ sha256: "aa", suggest, suggestWhy: "x", copies });

describe("item states", () => {
  it("says each state in plain words", () => {
    expect(itemBadge({ availability: "online" })).toBeNull();
    expect(itemBadge({ availability: "online", library: { id: "i", state: "local", rev: 1 } })).toBeNull();
    expect(itemBadge({ availability: "missing", library: { id: "i", state: "notLocal" } })?.text).toBe("Not on this box");
    const big = itemBadge({ availability: "missing", library: { id: "i", state: "notLocal", tooBig: true, size: 1.5 * 1024 ** 3 } });
    expect(big?.text).toBe("Fetch on request · 1.50 GB");
    expect(big?.fetch).toBe(true);
    expect(itemBadge({ availability: "online", library: { id: "i", state: "local", pinned: true } })).toBeNull();
    expect(itemBadge({ availability: "copying" })?.text).toBe("Fetching");
    expect(itemBadge({ availability: "missing", library: { id: "i", state: "fetching" } })?.text).toBe("Fetching");
    expect(itemBadge({ availability: "missing", library: { id: "i", state: "failed" } })?.long).toContain("tried again");
    expect(itemBadge({ availability: "missing" })).toMatchObject({ text: "File missing", warn: true });
    expect(itemBadge({ availability: "online", library: { id: "i", state: "missing" } })?.text).toBe("File missing");
    const choice = itemBadge({ availability: "online", library: { id: "i", state: "needsChoice" } });
    expect(choice).toMatchObject({ text: "Needs a choice", choice: true });
  });
});

describe("conflicts", () => {
  const c: LibraryConflict = {
    item: "i1",
    sentRev: 3,
    theirs: { id: "i1", path: "Motion/Loop.mp4", title: "Loop", kind: "video", size: 1, state: "local", rev: 5 },
    theirsData: { relink: { name: "Loop (Chapel)" }, trimIn: 2, trimOut: 14 },
    mine: { relink: { name: "Loop" } },
  };

  it("reads the 409's conflict, and nothing else", () => {
    expect(libraryConflictOf(new ApiRequestError("conflict", "changed", 409, null, c))).toEqual(c);
    expect(libraryConflictOf(new ApiRequestError("conflict", "changed", 409, null, null))).toBeNull();
    expect(libraryConflictOf(new ApiRequestError("conflict", "x", 409, null, { revision: "r" }))).toBeNull();
    expect(libraryConflictOf(new ApiRequestError("notFound", "x", 404, null, c))).toBeNull();
    expect(libraryConflictOf(new Error("x"))).toBeNull();
  });

  it("says what changed elsewhere", () => {
    const lines = conflictLines(c);
    expect(lines[0]).toBe("Name: theirs “Loop (Chapel)”, yours “Loop”");
    expect(lines[1]).toBe("Trim: theirs 0:02.0–0:14.0, yours none");
    expect(lines).toHaveLength(2);
    expect(conflictLines({ ...c, theirsData: {}, mine: {} })).toEqual(["Its details changed elsewhere (now “Loop”)."]);
    // A restore's conflict: what the item has now.
    expect(conflictLines({ ...c, mine: null })).toEqual(["Now: name “Loop (Chapel)”, trim 0:02.0–0:14.0"]);
  });

  it("sums a version up", () => {
    expect(dataSummary({ relink: { name: "A" }, gainDb: -3, posterAt: 1 })).toBe("name “A”, level -3 dB, poster at 0:01.0");
    expect(dataSummary(null)).toBe("no settings");
    const v: LibraryVersion = { id: "v", of: "i", at: 1000, by: "", was: { data: { "vesper-codex": { trimIn: 1 } } } };
    expect(versionLine(v, 1000 * 1000 + 30_000)).toEqual({ when: "just now", by: "this box", what: "trim from 0:01.0" });
    expect(versionLine({ ...v, by: "BOOTH (sam)" }, (1000 + 7200) * 1000).when).toBe("2 h ago");
  });
});

describe("duplicates", () => {
  it("keeps the person's pick, else the suggestion, else the first", () => {
    const g = group([copy("a"), copy("b"), copy("c")], "b");
    expect(keeperOf(g, undefined)).toBe("b");
    expect(keeperOf(g, "c")).toBe("c");
    expect(keeperOf(g, "gone")).toBe("b");
    expect(keeperOf(group([copy("a"), copy("b")]), undefined)).toBe("a");
  });

  it("merges every other copy the library may change", () => {
    const g = group([copy("a"), copy("b", { writable: false }), copy("c")], "a");
    expect(mergeBody(g, "a")).toEqual({ keep: "a", drop: ["c"] });
    expect(mergeBody(group([copy("a"), copy("b", { writable: false })]), "a")).toBeNull();
  });

  it("says where a copy is used and what a merge did", () => {
    expect(usesText(copy("a"))).toBe("Not used by Vesper");
    expect(usesText(copy("a", { holders: ["signage"] }))).toBe("In use by signage");
    expect(usesText(copy("a", { uses: [{ collection: "c", name: "Main", bins: ["Stills", "Walk-in"] }, { collection: "d", name: "Chapel", bins: [] }] }))).toBe(
      "Main: Stills, Walk-in · Chapel",
    );
    expect(mergeLine({ merged: ["b"], refused: [{ id: "c", why: "read-only" }] })).toBe("1 copy merged, 1 copy left as they are");
    expect(mergeLine({ merged: [], refused: [] })).toBe("Nothing to merge");
    expect(stillLooking(0)).toBeNull();
    expect(stillLooking(1)).toContain("Still looking at 1 file:");
    expect(sizeText(2_400_000)).toBe("2.3 MB");
  });
});
