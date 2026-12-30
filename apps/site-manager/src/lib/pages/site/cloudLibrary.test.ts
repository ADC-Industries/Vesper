import { describe, expect, it } from "vitest";
import type { CloudLibrary } from "$protocol";
import { draftOfLibrary, filesText, libraryBody, libraryChanged, libraryLine, libraryProblems, movingText, placeFixed } from "./cloudLibrary";

const none = { items: 0, bytes: 0 };
const still = { waiting: 0, done: 0, total: 0 };
const lib = (c: Partial<CloudLibrary> = {}): CloudLibrary => ({
  state: "off",
  location: "",
  keepFreeGb: 0,
  recordings: false,
  here: none,
  both: none,
  cloud: none,
  up: still,
  down: still,
  paused: false,
  problems: [],
  takeOver: false,
  ...c,
});

describe("the media library in the cloud", () => {
  it("starts off, with 50 GB to keep free", () => {
    const d = draftOfLibrary(lib());
    expect(d).toEqual({ on: false, location: "", keepFreeGb: 50, recordings: false });
    expect(libraryChanged(d, lib())).toBe(false);
    // What is filled in while it is off isn't a change of anything.
    expect(libraryChanged({ ...d, location: "nas" }, lib())).toBe(false);
    expect(libraryChanged({ ...d, on: true }, lib())).toBe(true);
  });

  it("needs a storage location and some space", () => {
    const d = { on: true, location: "", keepFreeGb: 2, recordings: false };
    expect(Object.keys(libraryProblems(d))).toEqual(["location", "keepFreeGb"]);
    expect(libraryProblems({ ...d, on: false })).toEqual({});
    expect(libraryProblems({ ...d, location: "nas", keepFreeGb: 5 })).toEqual({});
    // (An emptied number field.)
    expect(libraryProblems({ ...d, location: "nas", keepFreeGb: null as unknown as number })).toHaveProperty("keepFreeGb");
    expect(libraryBody({ ...d, location: "nas", keepFreeGb: 80 })).toEqual({ on: true, location: "nas", keepFreeGb: 80, recordings: false });
  });

  it("keeps the place while files are there", () => {
    expect(placeFixed(lib({ state: "on" }))).toBe(false);
    expect(placeFixed(lib({ state: "on", both: { items: 1, bytes: 1 } }))).toBe(true);
    expect(placeFixed(lib({ state: "copiesLeft", cloud: { items: 1, bytes: 1 } }))).toBe(true);
  });

  it("says how it stands", () => {
    expect(libraryLine(lib())).toEqual({ status: "off", text: "Off" });
    expect(libraryLine(lib({ state: "on" })).status).toBe("ok");
    expect(libraryLine(lib({ state: "on", problems: ["x"] })).status).toBe("warn");
    expect(libraryLine(lib({ state: "bringingBack" })).text).toContain("coming back");
    expect(libraryLine(lib({ state: "copiesLeft" })).text).toContain("still there");
    expect(filesText(none)).toBe("None");
    expect(filesText({ items: 1, bytes: 2048 })).toMatch(/^1 file, /);
  });

  it("says what is on its way", () => {
    expect(movingText(still)).toBeNull();
    expect(movingText({ ...still, waiting: 3 })).toBe("3 files waiting");
    expect(movingText({ waiting: 2, name: "Loop.mp4", done: 40, total: 100 })).toBe("“Loop.mp4”, 40%, then 2 more");
    expect(movingText({ waiting: 0, name: "Loop.mp4", done: 0, total: 0 })).toBe("“Loop.mp4”");
    expect(movingText({ waiting: 0, name: "Loop.mp4", done: 100, total: 100 })).toBe("“Loop.mp4”, 99%");
  });
});
