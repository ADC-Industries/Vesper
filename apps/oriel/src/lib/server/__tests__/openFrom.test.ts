import { describe, expect, it } from "vitest";
import type { CollectionItems, PackageImported, SiteCodex } from "$protocol";
import { filterItems, openSources, openedSummary, pickKey, pickedRefs, pickedText } from "../openFrom";

const items: CollectionItems = {
  collection: "col-1",
  presentations: [
    { id: "p1", name: "Amber Light", place: "Songs" },
    { id: "p2", name: "Évening Hymn", place: "Hymns" },
  ],
  playlists: [{ id: "l1", name: "Sunday", place: "Services / Winter" }],
};

describe("open from", () => {
  it("names the picked items for the package, playlists first", () => {
    const picked = new Set([pickKey("presentation", "p2"), pickKey("playlist", "l1"), "presentation:gone"]);
    expect(pickedRefs(items, picked)).toEqual([
      { kind: "playlistNode", id: "l1" },
      { kind: "presentation", id: "p2" },
    ]);
    expect(pickedRefs(null, picked)).toEqual([]);
    expect(pickedText(pickedRefs(items, picked))).toBe("1 playlist and 1 presentation");
    expect(pickedText([{ kind: "presentation", id: "a" }, { kind: "presentation", id: "b" }])).toBe("2 presentations");
  });

  it("filters by name or place, ignoring case and accents", () => {
    expect(filterItems(items.presentations, "evening").map((i) => i.id)).toEqual(["p2"]);
    expect(filterItems(items.presentations, "songs").map((i) => i.id)).toEqual(["p1"]);
    expect(filterItems(items.presentations, "  ").length).toBe(2);
  });

  it("offers the site's other Codexes, those that answer first", () => {
    const c = (serverId: string, name: string, extra: Partial<SiteCodex> = {}): SiteCodex => ({ serverId, name, addresses: [], siteServer: false, thisServer: false, online: true, ...extra });
    const list = openSources([c("here", "Here"), c("z", "Zed", { online: false }), c("b", "Laptop"), c("s", "Church", { siteServer: true })], "here");
    expect(list.map((x) => x.name)).toEqual(["Church", "Laptop", "Zed"]);
  });

  it("says what came of it", () => {
    const r = { collection: "c", created: false, added: 3, replaced: 1, same: 2, kept: 0, keptBoth: 0, media: 4, skipped: [], updated: 0, keptHere: 0, notRestored: 0 } as PackageImported;
    expect(openedSummary(r, "2 presentations", "Laptop", "Main")).toBe("Opened 2 presentations from Laptop into Main: 3 added, 2 already there, 1 replaced");
  });
});
