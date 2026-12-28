import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CollectionSummary, DeletedCollection } from "$protocol";
import type { SitePageState } from "../../site/sitePage.svelte";
import { boxState, hexOf, syncedText, toColor } from "./collections";
import { CollectionsState } from "./collections.svelte";

const counts = { presentations: 3, libraries: 1, playlists: 0, mediaAssets: 2, themes: 0, props: 0, stageLayouts: 0, transeptScenes: 0, transeptTitles: 0 };
const coll = (id: string, name: string, over: Record<string, unknown> = {}) => ({ collection: { id, name }, counts, revision: "1", active: false, documentBytes: 10, mediaBytes: 20, ...over }) as unknown as CollectionSummary;
const gone = (id: string, name: string) => ({ collection: { id, name }, counts, revision: "4", deletedAt: "2026-01-02T10:00:00Z", by: {}, trashItems: 0, documentBytes: 1, mediaBytes: 1 }) as unknown as DeletedCollection;

describe("words and colours", () => {
  it("goes from a swatch to the wire and back", () => {
    expect(hexOf(toColor("#6E5CE6"))).toBe("#6E5CE6");
    expect(hexOf(null)).toBeNull();
  });
  it("says how far a Vesper is", () => {
    expect(boxState({ online: false, behind: 0 }).text).toBe("Not heard from");
    expect(boxState({ online: true, behind: 0 }).text).toBe("Up to date");
    expect(boxState({ online: true, behind: 1 }).text).toBe("1 change behind");
    expect(syncedText({ showing: 3, synced: 2 })).toEqual({ text: "Synced to 2 of 3 Vespers", ok: false });
    expect(syncedText(null)).toBeNull();
  });
});

describe("looking after the collections", () => {
  let asked: { method: string; path: string; body?: unknown; revision?: string | null }[];
  let list: CollectionSummary[];
  let trash: DeletedCollection[];
  let yes: boolean[];
  let site: SitePageState;

  beforeEach(() => {
    asked = [];
    list = [coll("c1", "Main", { active: true }), coll("c2", "Youth")];
    trash = [gone("c9", "Old Campus")];
    yes = [];
    const rest = {
      get: async (path: string) => (asked.push({ method: "GET", path }), path === "/codex/collections" ? list : trash),
      request: async (method: string, path: string, body?: unknown, _query?: unknown, opts?: { ifMatch?: string | null }) => {
        asked.push({ method, path, body, revision: opts?.ifMatch });
        if (method === "GET") return path === "/codex/collections" ? list : trash;
        const c = coll("c2", "Youth", { revision: "2" });
        list = [list[0]!, c];
        return c;
      },
    };
    site = {
      rest: () => rest,
      has: () => true,
      admin: (_: string, fn: () => Promise<unknown>) => fn(),
      codexBox: (fn: (c: unknown, r: unknown) => unknown) => fn(null, rest),
      loadStorage: async () => {},
      askText: vi.fn(async () => "Youth"),
      confirm: vi.fn(async () => yes.shift() ?? false),
      notice: vi.fn(),
    } as unknown as SitePageState;
  });
  const changes = () => asked.filter((a) => a.method !== "GET");

  it("reads them with the trash", async () => {
    const s = new CollectionsState(site);
    await s.load();
    expect(s.problem).toBeNull();
    expect(s.list).toHaveLength(2);
    expect(s.nameOf("c2")).toBe("Youth");
    s.selected = "trash:c9";
    expect(s.currentDeleted?.collection.name).toBe("Old Campus");
  });

  it("never deletes the one this server shows, nor without a yes", async () => {
    const s = new CollectionsState(site);
    await s.load();
    await s.remove(s.list[0]!);
    expect(site.confirm).not.toHaveBeenCalled();
    await s.remove(s.list[1]!);
    expect(changes()).toEqual([]);
    yes = [true];
    await s.remove(s.list[1]!);
    expect(changes()).toHaveLength(1);
    expect(changes()[0]?.method).toBe("DELETE");
  });

  it("deletes for good only after two confirmations", async () => {
    const s = new CollectionsState(site);
    await s.load();
    yes = [true, false];
    await s.purge(s.trash[0]!);
    expect(changes()).toEqual([]);
    yes = [true, true];
    await s.purge(s.trash[0]!);
    expect(changes()).toHaveLength(1);
  });

  it("sends changes one after the other, each with the revision the one before left", async () => {
    const s = new CollectionsState(site);
    await s.load();
    const c = s.list[1]!;
    await Promise.all([s.update(c, { name: "Youth" }, "Renaming"), s.update(c, { color: null }, "Colour")]);
    expect(changes().map((x) => x.revision)).toEqual(["1", "2"]);
  });
});
