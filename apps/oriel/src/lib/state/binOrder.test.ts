// A bin shown sorted by "Last used" keeps its order while it stays open (bug run 8 R2): a file
// going live is stamped "now", and sorting by that at once moved the clicked tile and made Next
// ping-pong between two files. Reopening the bin, or choosing the sort again, takes the order
// afresh.

import { afterEach, describe, expect, it, vi } from "vitest";
import { FrozenUses, LiveUses } from "../lastUsed";
import { sortBinItems, type ListSort } from "../listSort";
import { stepAction } from "../pages/show/transport";
import { binOrder } from "./liveUses.svelte";
import { mediaState } from "./media.svelte";

const item = (id: string, lastUsedAt?: string) => ({ id, name: `Loop ${id}`, asset: `asset-${id}`, kind: "video", lastUsedAt });
const bin = { id: "bin-1", items: [item("a", "2026-12-01T10:00:00Z"), item("b", "2026-12-02T10:00:00Z"), item("c", "2026-12-03T10:00:00Z")] };
const byLastUsed: ListSort = { field: "lastUsed", dir: "desc" };

describe("a bin sorted by Last used", () => {
  afterEach(() => vi.restoreAllMocks());

  function world() {
    const uses = new LiveUses();
    uses.observe([], "2026-12-19T09:00:00Z");
    let t = 0;
    const goLive = (asset: string) => uses.observe([asset], `2026-12-19T10:00:${String(++t).padStart(2, "0")}Z`) && uses.observe([], "x");
    const frozen = new FrozenUses((a, s) => uses.at(a, s));
    const order = () => sortBinItems(bin.items, byLastUsed, frozen.of("binItems", bin, byLastUsed)).map((i) => i.asset);
    const next = (live: string) => stepAction({ d: 1, target: { asset: live, layer: "media" }, position: 0, list: order() });
    return { goLive, frozen, order, next };
  }

  it("keeps its order and Previous / Next neighbours while files go live", () => {
    const w = world();
    expect(w.order()).toEqual(["asset-c", "asset-b", "asset-a"]);
    // Next from c is b; b goes live (stamped now): it stays in place, Next goes on to a.
    expect(w.next("asset-c")).toEqual({ kind: "trigger", asset: "asset-b" });
    w.goLive("asset-b");
    expect(w.order()).toEqual(["asset-c", "asset-b", "asset-a"]);
    expect(w.next("asset-b")).toEqual({ kind: "trigger", asset: "asset-a" });
    w.goLive("asset-a");
    expect(w.order()).toEqual(["asset-c", "asset-b", "asset-a"]);
  });

  it("takes the order afresh when the bin is opened again or the sort chosen again", () => {
    const w = world();
    w.order();
    w.goLive("asset-a");
    expect(w.order()).toEqual(["asset-c", "asset-b", "asset-a"]);
    w.frozen.thaw("binItems");
    expect(w.order()).toEqual(["asset-a", "asset-c", "asset-b"]);
    expect(w.next("asset-a")).toEqual({ kind: "trigger", asset: "asset-c" });
    // Another sort, then Last used again: afresh.
    w.goLive("asset-b");
    sortBinItems(bin.items, { field: "name", dir: "asc" }, w.frozen.of("binItems", bin, { field: "name", dir: "asc" }));
    expect(w.order()).toEqual(["asset-b", "asset-a", "asset-c"]);
  });

  it("opening a bin on the Show page (Media or Audio tab) takes its order afresh", async () => {
    const thaw = vi.spyOn(binOrder, "thaw");
    await mediaState.selectMediaBin("bin-1");
    expect(thaw).toHaveBeenCalledWith("binItems");
    await mediaState.selectAudioSource({ kind: "bin", id: "bin-2" });
    expect(thaw).toHaveBeenCalledWith("audioBin");
  });
});
