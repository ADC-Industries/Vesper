import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PackagePreview } from "$protocol";
import type { PpProgress, PpScan, PpSent } from "../tauri";
import { libraryPage } from "./library.svelte";
import { importProPresenter, NEW_COLLECTION, ppImport, type PpDeps } from "./ppImport.svelte";
import { creds } from "./prefs";
import { shell } from "./shell.svelte";

const scan: PpScan = {
  scan: "s1",
  folder: "/home/someone/Documents/ProPresenter",
  name: "Made-up Church",
  identity: "11111111-2222-5333-8444-555555555555",
  sections: [
    {
      key: "libraries",
      label: "Libraries",
      config: false,
      items: [
        { kind: "library", id: "L1", name: "Made-up Songs" },
        { kind: "presentation", id: "p1", name: "Paper Lanterns", group: "L1" },
      ],
    },
    { key: "groups", label: "Groups", config: true, items: [{ kind: "globalGroup", id: "g1", name: "Chorus" }] },
  ],
  report: { counts: {}, missingMedia: [], unsupportedActions: {}, unmappedFeatures: {}, fonts: [], parseFailures: [] },
};

const preview = (items: PackagePreview["items"]): PackagePreview =>
  ({ id: "u1", manifest: { kind: "collection", source: { id: "c", name: "Made-up Church" }, documents: [], media: [] }, mediaBytes: 0, items }) as unknown as PackagePreview;

/** The Codex's answers (by "METHOD path") and what it was asked. */
let codex: Record<string, unknown>;
let asked: { method: string; path: string; body?: unknown; query?: unknown }[];

const rest = {
  baseUrl: "http://codex:5555",
  sessionHeader: () => ({ "X-Vesper-Session": "sess-1" }),
  get: vi.fn(async (path: string, query?: unknown) => {
    asked.push({ method: "GET", path, query });
    return codex[`GET ${path}`];
  }),
  request: vi.fn(async (method: string, path: string, body?: unknown) => {
    asked.push({ method, path, body });
    return codex[`${method} ${path}`];
  }),
};

let deps: PpDeps & { send: ReturnType<typeof vi.fn> };
const tick = () => new Promise((r) => setTimeout(r, 0));

describe("Import ▸ ProPresenter Library…", () => {
  beforeEach(() => {
    asked = [];
    codex = {
      "GET /codex/collections": [
        { collection: { id: "col-1", name: "Sunday Songs" }, counts: { presentations: 3, playlists: 1 } },
        { collection: { id: "col-2", name: "Made-up Church" }, counts: { presentations: 0, playlists: 0 } },
      ],
      "GET /codex/import-sources": { collection: "col-1", sources: [{ program: "proPresenter", library: "x", documents: 4, lastImport: "2026-11-01T00:00:00Z" }] },
      "GET /codex/package-imports/u1": preview([
        { kind: "presentation", id: "p1", name: "Paper Lanterns", class: "conflict", defaultChoice: "keepExisting" },
        { kind: "presentation", id: "p9", name: "Gone Song", class: "deletedHere", defaultChoice: "keepExisting" },
        { kind: "presentation", id: "p2", name: "Updated Song", class: "updated" },
      ]),
      "POST /codex/package-imports/u1/apply": { collection: "col-1", created: false, added: 0, replaced: 0, same: 0, kept: 1, keptBoth: 0, media: 0, updated: 1, keptHere: 0, notRestored: 1, skipped: [] },
    };
    deps = {
      defaultFolder: vi.fn(async () => "/home/someone/Documents/ProPresenter"),
      pickFolder: vi.fn(async () => "/elsewhere/ProPresenter"),
      scan: vi.fn(async () => scan),
      send: vi.fn(async (_s: string, _p: string[], _t: unknown, onProgress: (p: PpProgress) => void): Promise<PpSent> => {
        onProgress({ phase: "upload", done: 5, total: 10 });
        return { preview: preview([]), omitted: 1, missing: [{ name: "Walk-in", reason: "not found on this computer" }] };
      }),
      cancel: vi.fn(async () => {}),
      saveReport: vi.fn(async () => "/home/someone/report.txt"),
    };
    ppImport.deps = deps;
    vi.spyOn(libraryPage, "onCodexBox").mockImplementation((fn) => fn(rest as never, { token: () => "key-here", clientId: null }));
    vi.spyOn(creds, "pref").mockReturnValue(null);
    vi.spyOn(shell, "closeDialogs").mockReturnValue(true);
  });
  afterEach(() => {
    ppImport.close();
    vi.restoreAllMocks();
  });

  it("reads the library, picks the Codex and collection, ticks the configuration only the first time", async () => {
    importProPresenter();
    await tick();
    expect(shell.showPpImport).toBe(true);
    expect(ppImport.folder).toBe("/home/someone/Documents/ProPresenter");
    await ppImport.browse();
    expect(ppImport.folder).toBe("/elsewhere/ProPresenter");
    await ppImport.read();
    expect(deps.scan).toHaveBeenCalledWith("/elsewhere/ProPresenter");
    expect(ppImport.step).toBe("target");
    expect(ppImport.targets[0]?.here).toBe(true);
    await ppImport.pick(ppImport.targets[0]!);
    expect(ppImport.step).toBe("collection");
    // The collection named as the library is chosen.
    expect(ppImport.collection).toBe("col-2");
    expect(ppImport.newName).toBe("Made-up Church");

    // A new collection: the first import, everything ticked.
    ppImport.collection = NEW_COLLECTION;
    await ppImport.toItems();
    expect(ppImport.step).toBe("items");
    expect(ppImport.before).toBe(false);
    expect([...ppImport.picks].sort()).toEqual(["L1", "g1", "p1"]);

    // An existing collection that took a ProPresenter import: the configuration unticked.
    ppImport.backToCollection();
    ppImport.collection = "col-1";
    await ppImport.toItems();
    expect(asked.some((a) => a.path === "/codex/import-sources" && JSON.stringify(a.query) === JSON.stringify({ collection: "col-1" }))).toBe(true);
    expect(ppImport.before).toBe(true);
    expect([...ppImport.picks].sort()).toEqual(["L1", "p1"]);
  });

  it("sends, asks the conflicts, applies the choices and shows the report", async () => {
    await ppImport.open({ collectionName: "sunday songs" });
    await ppImport.read();
    await ppImport.pick(ppImport.targets[0]!);
    // The setup wizard's collection name: the existing one of that name.
    expect(ppImport.collection).toBe("col-1");
    await ppImport.toItems();
    await ppImport.send();
    const [scanId, picked, target] = deps.send.mock.calls[0]!;
    expect(scanId).toBe("s1");
    expect(picked).toEqual(["L1", "p1"]);
    expect(target).toEqual({ baseUrl: "http://codex:5555", token: "key-here", session: "sess-1" });
    // Previewed against the collection chosen.
    expect(asked.some((a) => a.path === "/codex/package-imports/u1" && JSON.stringify(a.query) === JSON.stringify({ collection: "col-1" }))).toBe(true);
    expect(ppImport.step).toBe("collisions");
    expect(ppImport.omitted).toBe(1);
    expect(ppImport.collisions?.deleted.map((i) => i.id)).toEqual(["p9"]);
    expect(ppImport.ready).toBe(false);
    const { chooseRest } = await import("../server/collisions");
    ppImport.collisions = chooseRest(ppImport.collisions!, "keepExisting");
    await ppImport.apply();
    const apply = asked.find((a) => a.path === "/codex/package-imports/u1/apply")!;
    expect(apply.body).toEqual({ collection: "col-1", decisions: [{ kind: "presentation", id: "p1", choice: "keepExisting" }] });
    expect(ppImport.step).toBe("report");
    expect(ppImport.report?.missing).toEqual([{ name: "Walk-in", reason: "not found on this computer" }]);
    expect(ppImport.report?.counts.find((c) => c.label.startsWith("Updated"))?.n).toBe(1);
    await ppImport.saveReport();
    expect(deps.saveReport).toHaveBeenCalledWith(expect.stringContaining("# ProPresenter import"), expect.stringMatching(/^ProPresenter import \d{4}-\d{2}-\d{2}\.txt$/));
    expect(ppImport.saved).toBe("/home/someone/report.txt");
  });

  it("goes back to the items when the send is cancelled, without a problem shown", async () => {
    deps.send.mockImplementationOnce(async () => {
      throw "cancelled";
    });
    await ppImport.open();
    await ppImport.read();
    await ppImport.pick(ppImport.targets[0]!);
    await ppImport.toItems();
    const p = ppImport.send();
    ppImport.cancelSend();
    await p;
    expect(deps.cancel).toHaveBeenCalled();
    expect(ppImport.step).toBe("items");
    expect(ppImport.problem).toBeNull();
  });

  it("refuses to send nothing, and says why a library can't be read", async () => {
    await ppImport.open();
    await ppImport.read();
    await ppImport.pick(ppImport.targets[0]!);
    await ppImport.toItems();
    ppImport.picks = new Set();
    await ppImport.send();
    expect(deps.send).not.toHaveBeenCalled();
    expect(ppImport.problem).toMatch(/Tick what to import/);
    (deps.scan as ReturnType<typeof vi.fn>).mockRejectedValueOnce("/x doesn't look like ProPresenter's data folder");
    ppImport.close();
    await ppImport.open();
    await ppImport.read();
    expect(ppImport.step).toBe("source");
    expect(ppImport.problem).toMatch(/doesn't look like/);
  });
});
