import { describe, expect, it } from "vitest";
import type { ContentChoice, ContentChoices } from "$protocol";
import {
  campusOf,
  choiceIndex,
  contentsLabel,
  contentsOptions,
  countText,
  deleteQuery,
  findTreeNode,
  folderTargets,
  holdsText,
  joinNames,
  removeFromBinAsk,
  scopeQuestion,
  sideLines,
  movedCount,
  putBackLine,
  syncedCampuses,
  whySentence,
} from "./contentChoices";

const choice = (why: ContentChoice["why"], more: Partial<ContentChoice> = {}): ContentChoice => ({
  kind: "presentation",
  id: "p1",
  why,
  by: { campus: "c2", name: "South Campus" },
  mine: { name: "Evening Ember", modifiedAt: "2026-12-16T19:20:00Z", count: 2 },
  theirs: { name: "Evening Ember", count: 3 },
  ...more,
});

describe("whySentence", () => {
  it("says what happened in one plain sentence per reason", () => {
    expect(whySentence(choice("changedElsewhere"))).toBe("“Evening Ember” was changed at South Campus while you changed it here.");
    expect(whySentence(choice("conflict"))).toBe("“Evening Ember” was kept twice: once with your changes here and once with South Campus's.");
    expect(whySentence(choice("bothCampuses"))).toBe("“Evening Ember” exists at both campuses, here and at South Campus, with different content.");
  });

  it("names the campus from the collection when the choice doesn't", () => {
    expect(campusOf(choice("conflict", { by: { campus: "c2" } }), ["North"])).toBe("North");
    expect(campusOf(choice("conflict", { by: undefined }), ["North", "East"])).toBe("another campus");
  });
});

describe("choiceIndex", () => {
  it("finds every waiting and held document by its ID", () => {
    const c: ContentChoices = {
      collections: [
        { collection: "col1", name: "Main Hall", synced: true, campuses: ["South Campus"], choices: [choice("conflict")], held: [{ kind: "theme", id: "t1", name: "Plain", reason: "newer" }] },
      ],
    };
    const ix = choiceIndex(c);
    expect(ix.get("p1")).toMatchObject({ type: "choice", collection: "col1", campuses: ["South Campus"] });
    expect(ix.get("t1")).toMatchObject({ type: "held", collection: "col1" });
    expect(ix.size).toBe(2);
    expect(choiceIndex(null).size).toBe(0);
  });
});

describe("sides", () => {
  it("lists a side's change time and count", () => {
    const when = (t: string | number) => `@${t}`;
    expect(sideLines("presentation", "mine", { name: "A", modifiedAt: "x", count: 1 }, when)).toEqual(["Changed @x", "1 slide"]);
    expect(sideLines("playlistNode", "theirs", { name: "A", fileChangedAt: 5, count: 7 }, when)).toEqual(["Changed @5", "7 items"]);
    expect(sideLines("theme", "theirs", undefined, when)).toEqual(["Not on this server"]);
    expect(countText("library", undefined)).toBeNull();
  });

  it("shows when the other campus made its change, else its modifiedAt, else when its file came", () => {
    const when = (t: string | number) => `@${t}`;
    const theirs = { name: "A", changedAt: 1, modifiedAt: "m", fileChangedAt: 3 };
    expect(sideLines("presentation", "theirs", theirs, when)).toEqual(["Changed @1"]);
    expect(sideLines("presentation", "theirs", { ...theirs, changedAt: undefined }, when)).toEqual(["Changed @m"]);
    expect(sideLines("presentation", "theirs", { name: "A", fileChangedAt: 3 }, when)).toEqual(["Changed @3"]);
  });

  it("shows only this server's modifiedAt for mine", () => {
    const when = (t: string | number) => `@${t}`;
    expect(sideLines("presentation", "mine", { name: "A", modifiedAt: "m", changedAt: 1, fileChangedAt: 3 }, when)).toEqual(["Changed @m"]);
    expect(sideLines("playlistNode", "mine", { name: "A", fileChangedAt: 3, count: 2 }, when)).toEqual(["2 items"]);
  });
});

describe("a delete's scope", () => {
  const list = [
    { collection: "a", name: "Main Hall", synced: true, campuses: ["South Campus", "East Campus"] },
    { collection: "b", name: "Youth", synced: false, campuses: [], playlistsSynced: true, playlistsCampuses: ["North Campus"] },
  ];

  it("asks for playlists by the playlists' own sync", () => {
    expect(syncedCampuses(list, "a", "playlists")).toBeNull();
    expect(syncedCampuses(list, "b", "playlists")).toEqual(["North Campus"]);
    expect(syncedCampuses(list, "b")).toBeNull();
  });

  it("asks only in a synced collection, naming its campuses", () => {
    expect(syncedCampuses(list, "a")).toEqual(["South Campus", "East Campus"]);
    expect(syncedCampuses(list, "b")).toBeNull();
    expect(syncedCampuses(list, null)).toBeNull();
    expect(scopeQuestion(["South Campus", "East Campus"])).toBe(
      "This is synced to South Campus and East Campus. Would you like to delete it only here, or at all synced locations?",
    );
  });

  it("asks the same question, worded for a bin, before taking items out of one", () => {
    expect(removeFromBinAsk("Backgrounds", ["Blue Waves.mp4"], ["South Campus"])).toEqual({
      title: "Remove “Blue Waves.mp4” from “Backgrounds”",
      message: "Its file stays in the collection.",
      campuses: ["South Campus"],
      act: "take it out of the bin",
    });
    const two = removeFromBinAsk("Backgrounds", ["Blue Waves.mp4", "Sunrise.jpg"], ["South Campus", "East Campus"]);
    expect(two.title).toBe("Remove 2 files from “Backgrounds”");
    expect(two.message).toBe("Their files stay in the collection.");
    expect(scopeQuestion(two.campuses, two.act)).toBe(
      "This is synced to South Campus and East Campus. Would you like to take them out of the bin only here, or at all synced locations?",
    );
    expect(scopeQuestion(["South Campus"], removeFromBinAsk("B", ["x"], ["South Campus"]).act)).toBe(
      "This is synced to South Campus. Would you like to take it out of the bin only here, or at all synced locations?",
    );
  });

  it("joins names in plain words", () => {
    expect(joinNames(["A"])).toBe("A");
    expect(joinNames(["A", "B", "C"])).toBe("A, B and C");
    expect(joinNames(["", "B"])).toBe("B");
  });

  it("offers only what the server allows for the contents", () => {
    expect(contentsOptions("bin")).toEqual(["trash", "move"]);
    expect(contentsOptions("playlistFolder")).toEqual(["up", "trash", "move"]);
    expect(contentsOptions("binFolder")).toEqual(["up", "trash", "move"]);
    expect(contentsLabel("up", "folder")).toBe("Move them up one level");
    expect(contentsLabel("trash", "bin")).toBe("Delete them (to the trash)");
    expect(contentsLabel("move", "bin")).toBe("Move them to another bin…");
  });

  it("sends the answer as the delete's query", () => {
    expect(deleteQuery({ everywhere: false })).toEqual({});
    expect(deleteQuery({ everywhere: true })).toEqual({ everywhere: "true" });
    expect(deleteQuery({ everywhere: false, contents: "move", to: "f2" })).toEqual({ contents: "move", to: "f2" });
    // A folder's top level: no `to`.
    expect(deleteQuery({ everywhere: false, contents: "move", to: null })).toEqual({ contents: "move" });
    expect(deleteQuery({ everywhere: true, contents: "trash", to: "x" })).toEqual({ everywhere: "true", contents: "trash" });
  });
});

describe("a folder's contents", () => {
  const tree = [
    {
      id: "f1",
      name: "Sundays",
      kind: "folder",
      children: [
        { id: "p1", name: "Morning", kind: "playlist", children: [] },
        { id: "f2", name: "Evening", kind: "folder", children: [{ id: "p2", name: "Late", kind: "playlist", children: [] }] },
      ],
    },
    { id: "f3", name: "Seasonal", kind: "folder", children: [] },
    { id: "p3", name: "Midweek", kind: "playlist", children: [] },
  ];

  it("says what a folder holds", () => {
    expect(holdsText(findTreeNode(tree, "f1")!.children)).toBe("1 playlist and 1 folder");
    expect(holdsText([{ kind: "playlist" }, { kind: "playlist" }])).toBe("2 playlists");
  });

  it("offers the top level and every folder outside the deleted one", () => {
    expect(folderTargets(tree, "f1")).toEqual([
      { value: "", label: "The top level" },
      { value: "f3", label: "Seasonal" },
    ]);
    expect(folderTargets(tree, "f3").map((t) => t.label)).toEqual(["The top level", "Sundays", "Sundays › Evening"]);
  });
});

describe("putting moved contents back", () => {
  const moved = (playlists: number, items: number[] = [], bins = 0) => ({
    playlists: Array.from({ length: playlists }, (_, i) => ({ id: `p${i}`, from: "f", sortKey: "a0", to: null })),
    items: items.map((n, i) => ({ from: "b", to: `k${i}`, items: Array.from({ length: n }, (_, j) => `i${i}-${j}`) })),
    bins: Array.from({ length: bins }, (_, i) => ({ id: `b${i}`, from: ["Motion"], to: [] })),
  });

  it("counts what moved, in words", () => {
    expect(movedCount(moved(5))).toEqual({ n: 5, one: "playlist", many: "playlists" });
    expect(movedCount(moved(0, [2, 3]))).toEqual({ n: 5, one: "file", many: "files" });
    expect(movedCount(moved(0, [], 2))).toEqual({ n: 2, one: "bin", many: "bins" });
    expect(movedCount(undefined).n).toBe(0);
  });

  it("says how many went back only when fewer did", () => {
    expect(putBackLine(moved(5), 3)).toBe("3 of 5 playlists went back; the others were moved since.");
    expect(putBackLine(moved(0, [2]), 0)).toBe("0 of 2 files went back; the others were moved since.");
    expect(putBackLine(moved(5), 5)).toBeNull();
    expect(putBackLine(moved(5), undefined)).toBeNull();
    expect(putBackLine(moved(0), 0)).toBeNull();
  });
});
