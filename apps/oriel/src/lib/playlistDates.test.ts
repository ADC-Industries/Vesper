import { describe, expect, it } from "vitest";
import { dateNote, dateText, keepOf, keepText, serverRows } from "./playlistDates";

const now = new Date(2026, 11, 26, 23, 30);

describe("a playlist's date", () => {
  it("reads as the calendar day it is, whatever the time zone", () => {
    expect(dateNote({ date: "2026-12-27" }, now)).toBe("Sun 27 Dec");
    expect(dateNote({ date: "2026-12-26", time: "09:00" }, now)).toBe("Today");
    expect(dateNote({ date: "2027-01-03" }, now)).toBe("Sun 3 Jan");
    expect(dateNote({ date: "2027-12-26" }, now)).toBe("Sun 26 Dec 2027");
    expect(dateNote({ date: "2026-04-05" }, now)).toBe("Sun 5 Apr 2026");
    expect(dateText({ date: "2026-12-27", time: "10:00" })).toBe("Sunday 27 Dec 2026, 10:00");
    expect(dateText({ date: "2026-12-27" })).toBe("Sunday 27 Dec 2026");
  });
  it("says nothing without one, or with one it can't read", () => {
    expect(dateNote(undefined, now)).toBeNull();
    expect(dateNote({ date: "2026-02-30" }, now)).toBeNull();
    expect(dateText({ date: "soon" })).toBeNull();
  });
});

describe("keep downloaded", () => {
  const site = [
    { serverId: "main", name: "Church", shows: "main" },
    { serverId: "chapel", name: "Chapel", shows: "main" },
    { serverId: "hall", name: "Hall", shows: "hall" },
  ];
  it("says where", () => {
    expect(keepText(undefined)).toBeNull();
    expect(keepText({ on: "off" })).toBeNull();
    expect(keepText({ on: "everywhere" })).toBe("Kept downloaded on every server");
    expect(keepText({ on: "servers", servers: [{ id: "chapel", name: "Chapel" }, { id: "x" }] })).toBe("Kept downloaded on Chapel, a server");
  });
  it("lists the site's servers, and a chosen one that is gone", () => {
    const rows = serverRows(site, [{ id: "chapel", name: "Chapel" }, { id: "old", name: "Old laptop" }], "main", true);
    expect(rows.map((r) => [r.id, r.holds, r.gone, r.note])).toEqual([
      ["main", true, false, "Holds the library: always has everything"],
      ["chapel", false, false, null],
      ["hall", false, false, "Shows another library now"],
      ["old", false, true, "No longer in this site"],
    ]);
  });
  it("doesn't call a server gone while the site can't be asked", () => {
    expect(serverRows([], [{ id: "old", name: "Old laptop" }], null, false)).toEqual([{ id: "old", name: "Old laptop", holds: false, gone: false, note: "Can't be checked now" }]);
  });
  it("makes the mark, off when no server is chosen", () => {
    const rows = serverRows(site, [], "main", true);
    expect(keepOf("everywhere", new Set(), rows)).toEqual({ on: "everywhere" });
    expect(keepOf("servers", new Set(["chapel"]), rows)).toEqual({ on: "servers", servers: [{ id: "chapel", name: "Chapel" }] });
    expect(keepOf("servers", new Set(), rows)).toEqual({ on: "off" });
    expect(keepOf("off", new Set(["chapel"]), rows)).toEqual({ on: "off" });
  });
});
