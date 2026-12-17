import { describe, expect, it } from "vitest";
import type { BoxReadiness, LibrarySharingSettings, MediaReadiness } from "$protocol";
import { boxLine, entryOf, limitText, offeredBy, parseLimit, readyMark, sameSharing, sharedLine, spaceLine, withEntry, worstBox } from "./campuses";

const box = (name: string, local: number, more: Partial<BoxReadiness> = {}): BoxReadiness => ({
  name,
  fingerprint: name,
  codex: false,
  asOf: "2026-12-15T10:00:00Z",
  local,
  fetching: 0,
  fetchingDone: 0,
  fetchingTotal: 0,
  notLocal: 0,
  tooBig: 0,
  failed: [],
  needsChoice: 0,
  notReady: [],
  pinned: 0,
  bytesUsed: 0,
  capBytes: 0,
  freeBytes: 0,
  ...more,
});

describe("campuses", () => {
  it("says whether a playlist's media are ready, naming the box furthest behind", () => {
    const r: MediaReadiness = { items: 40, boxes: [box("Codex box", 40, { codex: true }), box("Lobby box", 37), box("Stage box", 39)] };
    expect(worstBox(r)?.name).toBe("Lobby box");
    expect(readyMark(r)).toEqual({ ready: false, text: "3 of 40 not on Lobby box yet", count: 3 });
    expect(readyMark({ items: 2, boxes: [box("A", 2), box("B", 2)] })).toEqual({ ready: true, text: "Media ready on every box", count: 0 });
    expect(readyMark({ items: 2, boxes: [box("A", 2)] })).toEqual({ ready: true, text: "Media ready", count: 0 });
    expect(readyMark({ items: 0, boxes: [box("A", 0)] })).toBeNull();
  });

  it("puts a box's state and space in a line", () => {
    const b = box("Lobby box", 37, { fetching: 1, fetchingDone: 45, fetchingTotal: 100, notLocal: 1, failed: [{ id: "i", why: "no room" }], pinned: 40, bytesUsed: 3.2 * 1024 ** 3, capBytes: 32 * 1024 ** 3 });
    expect(boxLine(b, 40)).toBe("37 of 40 here · 1 copying (45 %) · 1 not here · 1 failed");
    expect(spaceLine(b)).toBe("40 kept ready · 3.2 GB of 32.0 GB");
    expect(spaceLine(box("Codex", 1, { freeBytes: 120 * 1024 ** 3 }))).toBe("120.0 GB free");
    expect(boxLine(box("Codex", 1, { needsChoice: 2 }), 3)).toBe("1 of 3 here · 2 need a choice");
    expect(boxLine(box("Codex", 1, { codex: true, notLocal: 2, tooBig: 1 }), 3)).toBe("1 of 3 here · 2 not here (1 fetch on request)");
  });

  it("edits one collection's entry, defaults left out, and compares settings", () => {
    const s: LibrarySharingSettings = { enabled: true, place: { kind: "folder", path: "/mnt/share" }, campusName: "North", keepFiles: "all", syncMaxMb: 1024, collections: [] };
    expect(entryOf(s, "c1")).toEqual({ collection: "c1", mode: "notShared", keepReady: true });
    const shared = withEntry(s, { collection: "c1", mode: "publish", keepReady: true });
    expect(shared.collections).toEqual([{ collection: "c1", mode: "publish", keepReady: true }]);
    expect(withEntry(shared, { collection: "c1", mode: "notShared", keepReady: true }).collections).toEqual([]);
    expect(sameSharing(s, { ...s, place: { kind: "folder", path: " /mnt/share " } })).toBe(true);
    expect(sameSharing(s, shared)).toBe(false);
    expect(sameSharing(s, { ...s, syncMaxMb: 0 })).toBe(false);
    expect(sameSharing(s, { ...s, enabled: false })).toBe(false);
    expect(sharedLine({ set: "s", mode: "both", campuses: ["South"], waiting: 2, needsChoice: 1, failed: 0, errors: [] })).toBe(
      "2 files on the way · 1 needs a choice · with South",
    );
    expect(sharedLine({ set: "s", mode: "publish", campuses: [], waiting: 0, needsChoice: 0, failed: 0, errors: [] })).toBe("up to date");
  });

  it("says and reads the size limit", () => {
    expect(limitText(1024)).toBe("1 GB");
    expect(limitText(0)).toBe("no limit");
    expect(limitText(1536)).toBe("1.5 GB");
    expect(limitText(500)).toBe("500 MB");
    expect(parseLimit(" 2048 ")).toBe(2048);
    expect(parseLimit("0")).toBe(0);
    expect(parseLimit("")).toBeNull();
    expect(parseLimit("1.5")).toBeNull();
    expect(parseLimit("-1")).toBeNull();
    expect(parseLimit("2000000")).toBeNull();
  });
});

describe("offeredBy", () => {
  it("says how many campuses share an offered collection", () => {
    expect(offeredBy(0)).toBe("");
    expect(offeredBy(1)).toBe("from another campus");
    expect(offeredBy(3)).toBe("from 3 campuses");
  });
});
