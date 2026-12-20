import { describe, expect, it } from "vitest";
import { contentsLabel, contentsOptions, deleteQuery, findTreeNode, folderTargets, holdsText, joinNames, movedCount, putBackLine } from "./deletes";

describe("a delete's questions", () => {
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
    expect(deleteQuery(undefined)).toEqual({});
    expect(deleteQuery({})).toEqual({});
    expect(deleteQuery({ contents: "move", to: "f2" })).toEqual({ contents: "move", to: "f2" });
    // A folder's top level: no `to`.
    expect(deleteQuery({ contents: "move", to: null })).toEqual({ contents: "move" });
    expect(deleteQuery({ contents: "trash", to: "x" })).toEqual({ contents: "trash" });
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
