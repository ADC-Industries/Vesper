import { describe, expect, it } from "vitest";
import type { PackageImported, PackagePreviewItem } from "$protocol";
import { applyChoices, collisionState, restoring, setRestore } from "../collisions";
import { classCounts, classCountsText } from "../packages";
import {
  countText,
  defaultPicks,
  filterItems,
  importedBefore,
  importReport,
  pickedCount,
  pickedIds,
  progressText,
  reportFileName,
  reportText,
  setItem,
  setSection,
  tickState,
} from "../ppImport";
import type { PpPickSection, PpReport } from "../../tauri";

const sections: PpPickSection[] = [
  {
    key: "libraries",
    label: "Libraries",
    config: false,
    items: [
      { kind: "library", id: "L1", name: "Made-up Songs" },
      { kind: "presentation", id: "p1", name: "Paper Lanterns", group: "L1" },
      { kind: "presentation", id: "p2", name: "Quiet Harbour", group: "L1" },
      { kind: "library", id: "L2", name: "Readings" },
      { kind: "presentation", id: "p3", name: "Morning Psalm", group: "L2" },
    ],
  },
  { key: "playlists", label: "Playlists", config: false, items: [{ kind: "playlistNode", id: "pl1", name: "Week 1", group: "Sundays" }] },
  { key: "groups", label: "Groups", config: true, items: [{ kind: "globalGroup", id: "g1", name: "Chorus" }] },
  { key: "macros", label: "Macros", config: true, unavailable: "Not imported yet", items: [{ kind: "macro", id: "m1", name: "Walk-in" }] },
];
const libs = sections[0]!;

describe("ProPresenter import: the item picker", () => {
  it("ticks everything by default, the configuration only on the first import", () => {
    const first = defaultPicks(sections, true);
    expect([...first].sort()).toEqual(["L1", "L2", "g1", "p1", "p2", "p3", "pl1"]);
    const again = defaultPicks(sections, false);
    expect(again.has("g1")).toBe(false);
    expect(again.has("p1")).toBe(true);
    // A section a collection can't take is never ticked nor sent.
    expect(first.has("m1")).toBe(false);
    expect(pickedIds(new Set([...first, "m1"]), sections)).not.toContain("m1");
    expect(importedBefore({ collection: "c", sources: [{ program: "proPresenter", library: "x", documents: 3, lastImport: "2026-11-01T00:00:00Z" }] })).toBe(true);
    expect(importedBefore({ collection: "c", sources: [] })).toBe(false);
    expect(importedBefore(null)).toBe(false);
  });

  it("ticks a library with its presentations, and counts per section", () => {
    let on = setItem(new Set(), libs, libs.items[0]!, true);
    expect([...on].sort()).toEqual(["L1", "p1", "p2"]);
    expect(countText(on, libs)).toBe("2 of 3");
    expect(tickState(on, libs.items.filter((i) => i.group === "L1"))).toBe("all");
    on = setItem(on, libs, libs.items[1]!, false);
    expect(tickState(on, libs.items.filter((i) => i.group === "L1"))).toBe("some");
    on = setItem(on, libs, libs.items[2]!, false);
    expect(on.has("L1")).toBe(false);
    // A song ticked ticks its library.
    on = setItem(on, libs, libs.items[4]!, true);
    expect(on.has("L2")).toBe(true);
    expect(setSection(on, libs, false).size).toBe(0);
    expect(pickedCount(setSection(new Set(), libs, true), sections)).toBe(3);
  });

  it("searches names and folders, keeping a matching song's library", () => {
    expect(filterItems(libs, "harb").map((i) => i.id)).toEqual(["L1", "p2"]);
    expect(filterItems(libs, "readings").map((i) => i.id)).toEqual(["L2"]);
    expect(filterItems(sections[1]!, "sundays").map((i) => i.id)).toEqual(["pl1"]);
    expect(filterItems(libs, " ")).toBe(libs.items);
    // Ticking a section during a search ticks what is shown.
    const on = setSection(new Set(), libs, true, filterItems(libs, "harb"));
    expect([...on].sort()).toEqual(["L1", "p2"]);
  });

  it("says what step is under way", () => {
    expect(progressText(null, "Hall")).toBe("Starting…");
    expect(progressText({ phase: "hash", done: 0, total: 0 }, "Hall")).toBe("Reading the media files…");
    expect(progressText({ phase: "upload", done: 5 * 1024 * 1024, total: 10 * 1024 * 1024 }, "Hall")).toBe("Sending to Hall… 5.0 MB of 10.0 MB");
    expect(progressText({ phase: "have", done: 0, total: 3 }, "Hall")).toBe("Asking Hall which media files it has…");
  });
});

describe("ProPresenter import: re-imports and the report", () => {
  const items: PackagePreviewItem[] = [
    { kind: "presentation", id: "a", name: "Same", class: "identical" },
    { kind: "presentation", id: "b", name: "Changed There", class: "updated" },
    { kind: "presentation", id: "c", name: "Edited Here", class: "editedHere" },
    { kind: "presentation", id: "d", name: "Both", class: "conflict", defaultChoice: "keepExisting" },
    { kind: "presentation", id: "e", name: "Deleted Here", class: "deletedHere", defaultChoice: "keepExisting" },
  ];

  it("lists the deleted ones unticked, restored only when ticked", () => {
    const s = collisionState(items);
    expect(s.deleted.map((i) => i.id)).toEqual(["e"]);
    expect(restoring(s, items[4]!)).toBe(false);
    expect(applyChoices(s)).toEqual({});
    const t = setRestore(s, items[4]!, true);
    expect(applyChoices(t)).toEqual({ decisions: [{ kind: "presentation", id: "e", choice: "replace" }] });
    expect(applyChoices(setRestore(t, items[4]!, false))).toEqual({});
    expect(classCountsText(classCounts(items), "ProPresenter")).toBe(
      "0 new, 1 already there, 1 changed in ProPresenter, 1 edited here, 1 changed on both sides, 1 deleted here",
    );
    // Send to's words stay.
    expect(classCountsText(classCounts([{ kind: "presentation", id: "x", name: "X", class: "conflict" }]))).toBe("0 new, 0 already there, 1 different here");
  });

  it("reports what came of it and what didn't come over", () => {
    const r: PackageImported = {
      collection: "c",
      created: false,
      added: 3,
      replaced: 0,
      same: 4,
      kept: 1,
      keptBoth: 1,
      media: 2,
      updated: 2,
      keptHere: 1,
      notRestored: 1,
      skipped: [{ kind: "presentation", id: "z", name: "Broken", reason: "invalid" }],
    };
    const report: PpReport = {
      counts: {},
      missingMedia: [],
      unsupportedActions: { "action.audienceLook": 3 },
      unmappedFeatures: { "slide.buildIn": 7 },
      fonts: [
        { family: "Made-up Sans", uses: 4, availability: "proprietary", substitute: "Open Sans" },
        { family: "Free Font", uses: 2, availability: "free", substitute: null },
      ],
      parseFailures: [{ file: "Libraries/Bad.pro", error: "not protobuf" }],
    };
    const v = importReport(r, [{ name: "Walk-in", reason: "not found on this computer" }], report);
    expect(v.counts.map((c) => [c.label, c.n])).toEqual([
      ["Added", 4],
      ["Updated (changed in ProPresenter)", 2],
      ["Kept (edited here)", 1],
      ["Kept as they were", 1],
      ["Already there", 4],
      ["Not restored (deleted here)", 1],
      ["Skipped", 1],
      ["Media files", 2],
    ]);
    expect(v.fonts).toEqual([{ family: "Made-up Sans", substitute: "Open Sans" }]);
    expect(v.noEquivalent.map((f) => f.feature)).toEqual(["slide.buildIn", "action.audienceLook"]);
    const text = reportText(v, { library: "Made-up Church", folder: "/tmp/ProPresenter", target: "Hall ▸ Songs", at: new Date("2026-12-01T20:00:00Z") });
    expect(text).toContain("- Updated (changed in ProPresenter): 2");
    expect(text).toContain("## Media files not found (1)\n\n- Walk-in: not found on this computer");
    expect(text).toContain("Made-up Sans → Open Sans");
    expect(text).toContain("Libraries/Bad.pro: not protobuf");
    expect(reportFileName(new Date(2026, 11, 1))).toBe("ProPresenter import 2026-12-01.txt");
  });
});
