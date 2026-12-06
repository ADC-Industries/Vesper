import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PackagePreview } from "$protocol";
import type { PpProgress, PpScan, PpSent } from "../tauri";
import { libraryPage } from "./library.svelte";
import { choose } from "../server/collisions";
import { importProPresenter, NEW_COLLECTION, ppImport, type PpDeps } from "./ppImport.svelte";
import { creds } from "./prefs";
import { session } from "./session.svelte";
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
  screens: [],
  lookUses: [],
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

let deps: PpDeps & { send: ReturnType<typeof vi.fn>; serverDocuments: ReturnType<typeof vi.fn> };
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
      serverDocuments: vi.fn(async () => ({ looks: [], masks: [], audioInputs: [], audioInputDevices: [], uses: 0 })),
      send: vi.fn(async (_s: string, _p: string[], _t: unknown, onProgress: (p: PpProgress) => void): Promise<PpSent> => {
        onProgress({ phase: "upload", done: 5, total: 10 });
        return { preview: preview([]), omitted: 1, missing: [{ name: "Walk-in", reason: "not found on this computer" }] };
      }),
      cancel: vi.fn(async () => {}),
      saveReport: vi.fn(async () => "/home/someone/report.txt"),
      sleep: vi.fn(async () => {}),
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

  it("sends the looks to the chosen Vesper first, screens matched, then the package naming their new IDs", async () => {
    const withLooks: PpScan = {
      ...scan,
      sections: [
        ...scan.sections,
        { key: "looks", label: "Looks", config: true, server: true, items: [{ kind: "look", id: "k1", name: "Lyrics" }] },
      ],
      screens: [
        { id: "s1", name: "Front", stage: false },
        { id: "s2", name: "Side", stage: false },
      ],
      lookUses: [{ look: "k1", screens: ["s1", "s2"], masks: [] }],
    };
    (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(withLooks);
    const look = { id: "k1", name: "Lyrics", schemaVersion: 1 };
    deps.serverDocuments.mockResolvedValue({ looks: [look], masks: [], uses: 1 });
    const serverAsked: { method: string; path: string; body?: unknown }[] = [];
    const serverRest = {
      screens: vi.fn(async () => [
        { id: "v1", name: "FRONT", kind: { type: "audience" } },
        { id: "v2", name: "Back", kind: { type: "audience" } },
      ]),
      previewLookImport: vi.fn(async (body: unknown) => {
        serverAsked.push({ method: "POST", path: "/looks/import", body });
        return { items: [{ kind: "look", id: "k1", name: "Lyrics", class: "sameName", existing: { id: "x1", name: "lyrics" }, defaultChoice: "keepBoth" }] };
      }),
      applyLookImport: vi.fn(async (body: unknown) => {
        serverAsked.push({ method: "POST", path: "/looks/import/apply", body });
        return { added: 0, replaced: 1, same: 0, kept: 0, keptBoth: 0, skipped: [], remapped: [{ from: "k1", to: "x1" }] };
      }),
    };
    const before = session.conn;
    session.conn = { rest: serverRest } as never;
    try {
      await ppImport.open();
      await ppImport.read();
      await ppImport.pick(ppImport.targets[0]!);
      // (A first import: the configuration, looks too, ticked.)
      ppImport.collection = NEW_COLLECTION;
      await ppImport.toItems();
      expect(ppImport.picks.has("k1")).toBe(true);
      expect(ppImport.hasServerPicks).toBe(true);
      await ppImport.next();
      expect(ppImport.step).toBe("server");
      expect(deps.send).not.toHaveBeenCalled();
      await ppImport.pickServer(ppImport.targets[0]!);
      expect(ppImport.step).toBe("screens");
      // Only the exact name (any case) is chosen; the user picks the rest.
      expect(ppImport.matched).toEqual({ s1: "v1", s2: null });
      ppImport.match("s2", "v2");
      await ppImport.previewLooks();
      expect(deps.serverDocuments).toHaveBeenCalledWith("s1", ["k1"], { s1: "v1", s2: "v2" });
      expect(serverAsked[0]?.body).toEqual({ looks: [look], masks: [], program: "proPresenter" });
      // A look of the same name there: asked (kept both by default), not applied yet.
      expect(ppImport.step).toBe("lookCollisions");
      const { setSameName } = await import("../server/collisions");
      ppImport.lookCollisions = setSameName(ppImport.lookCollisions!, ppImport.lookCollisions!.sameName[0]!, "replace");
      await ppImport.applyLooks();
      expect(serverAsked[1]?.body).toEqual({ looks: [look], masks: [], program: "proPresenter", decisions: [{ kind: "look", id: "k1", choice: "replace" }] });
      // Then the package, its macros following the look's ID there.
      expect(deps.send).toHaveBeenCalled();
      const call = deps.send.mock.calls[0]!;
      expect(call[1]).toEqual(["L1", "p1", "g1", "k1"]);
      expect(call[4]).toEqual({ k1: "x1" });
      // (Nothing to ask in a new collection: applied straight on.)
      expect(ppImport.step).toBe("report");
      expect(ppImport.report?.looks?.find((c) => c.label === "Replaced")?.n).toBe(1);
    } finally {
      session.conn = before;
      (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(scan);
    }
  });

  it("goes straight to the report when only looks were ticked and they use nothing", async () => {
    const onlyLooks: PpScan = {
      ...scan,
      sections: [{ key: "looks", label: "Looks", config: true, server: true, items: [{ kind: "look", id: "k1", name: "Lyrics" }] }],
      screens: [],
      lookUses: [{ look: "k1", screens: [], masks: [] }],
    };
    (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(onlyLooks);
    deps.serverDocuments.mockResolvedValue({ looks: [{ id: "k1", name: "Lyrics" }], masks: [], uses: 0 });
    const serverRest = {
      screens: vi.fn(async () => []),
      previewLookImport: vi.fn(async () => ({ items: [{ kind: "look", id: "k1", name: "Lyrics", class: "new" }] })),
      applyLookImport: vi.fn(async () => ({ added: 1, replaced: 0, same: 0, kept: 0, keptBoth: 0, skipped: [] })),
    };
    const before = session.conn;
    session.conn = { rest: serverRest } as never;
    try {
      await ppImport.open();
      await ppImport.read();
      await ppImport.pick(ppImport.targets[0]!);
      ppImport.collection = NEW_COLLECTION;
      await ppImport.toItems();
      await ppImport.next();
      // No screens to match: compared and, nothing to ask, written at once.
      await ppImport.pickServer(ppImport.targets[0]!);
      expect(serverRest.applyLookImport).toHaveBeenCalled();
      expect(deps.send).not.toHaveBeenCalled();
      expect(ppImport.step).toBe("report");
      expect(ppImport.report?.looks?.[0]).toEqual({ label: "Added", n: 1 });
      expect(ppImport.report?.counts).toEqual([]);
    } finally {
      session.conn = before;
      (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(scan);
    }
  });

  it("sends the audio inputs with the sound devices that Vesper has by name, and reports the others", async () => {
    const onlyInputs: PpScan = {
      ...scan,
      sections: [
        ...scan.sections,
        {
          key: "audioInputs",
          label: "Audio inputs",
          config: true,
          server: true,
          items: [
            { kind: "audioInput", id: "a1", name: "Pulpit Mic" },
            { kind: "audioInput", id: "a2", name: "Choir Mics" },
          ],
        },
      ],
    };
    (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(onlyInputs);
    const inputs = [
      { schemaVersion: 2, id: "a1", name: "Pulpit Mic", mode: "on" as const },
      { schemaVersion: 2, id: "a2", name: "Choir Mics" },
    ];
    deps.serverDocuments.mockResolvedValue({
      looks: [],
      masks: [],
      audioInputs: inputs,
      audioInputDevices: [
        { schemaVersion: 1, input: "a1", source: { type: "device", name: "USB Audio Interface" } },
        { schemaVersion: 1, input: "a2", source: { type: "device", name: "The Old PC's Interface" } },
      ],
      uses: 0,
    });
    const serverRest = {
      screens: vi.fn(async () => []),
      audioInputDevices: vi.fn(async () => [{ name: "hw:CARD=USB,DEV=0", description: "USB Audio Interface" }]),
      previewLookImport: vi.fn(async () => ({
        items: [
          { kind: "audioInput", id: "a1", name: "Pulpit Mic", class: "new" },
          { kind: "audioInput", id: "a2", name: "Choir Mics", class: "conflict", defaultChoice: "keepExisting" },
        ],
      })),
      applyLookImport: vi.fn(async () => ({ added: 1, replaced: 0, same: 0, kept: 0, keptBoth: 1, skipped: [], noDevice: ["Choir Mics (ProPresenter)"], remapped: [{ from: "a2", to: "a9" }] })),
    };
    const before = session.conn;
    session.conn = { rest: serverRest } as never;
    try {
      await ppImport.open();
      await ppImport.read();
      await ppImport.pick(ppImport.targets[0]!);
      ppImport.collection = NEW_COLLECTION;
      await ppImport.toItems();
      // (A first import: the configuration, audio inputs too, ticked.)
      expect(ppImport.serverWhat).toBe("Audio inputs");
      await ppImport.next();
      expect(ppImport.step).toBe("server");
      // No screens to match: compared there, the conflict asked.
      await ppImport.pickServer(ppImport.targets[0]!);
      expect(ppImport.step).toBe("lookCollisions");
      const want = { looks: [], masks: [], audioInputs: inputs, audioInputBindings: [{ schemaVersion: 1, input: "a1", source: { type: "device", name: "hw:CARD=USB,DEV=0" } }], program: "proPresenter" };
      expect(serverRest.previewLookImport).toHaveBeenCalledWith(want);
      expect(ppImport.inputDevices).toHaveLength(1);
      ppImport.lookCollisions = choose(ppImport.lookCollisions!, "keepBoth");
      await ppImport.applyLooks();
      expect(serverRest.applyLookImport).toHaveBeenCalledWith({ ...want, decisions: [{ kind: "audioInput", id: "a2", choice: "keepBoth" }] });
      // The package's actions follow the kept-both copy's ID.
      expect(deps.send.mock.calls[0]?.[4]).toEqual({ a2: "a9" });
      // (Nothing to ask in a new collection: applied straight on.)
      expect(ppImport.step).toBe("report");
      expect(ppImport.report?.noDevice).toEqual(["Choir Mics (ProPresenter)"]);
    } finally {
      session.conn = before;
      (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(scan);
    }
  });

  it("matches a stage screen and sets the looks' stage themes and Theme rows once the package brought their stage layouts and themes", async () => {
    const withStage: PpScan = {
      ...scan,
      sections: [...scan.sections, { key: "looks", label: "Looks", config: true, server: true, items: [{ kind: "look", id: "k1", name: "Worship" }] }],
      screens: [
        { id: "s1", name: "Front", stage: false },
        { id: "s9", name: "Band Monitor", stage: true },
      ],
      lookUses: [{ look: "k1", screens: ["s1", "s9"], masks: [] }],
    };
    (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(withStage);
    const theme = { screen: "v9", layout: { id: "sl-band", name: "Band" } };
    const row = { theme: { id: "th-lower", name: "Lower Third" }, slide: "ts-1" };
    deps.serverDocuments.mockResolvedValue({ looks: [{ id: "k1", name: "Worship", screens: [{ screen: "v1", templateOverride: row }], stageScreens: [theme] }], masks: [], uses: 1 });
    const bodies: unknown[] = [];
    let layoutAsks = 0;
    let themeAsks = 0;
    const serverRest = {
      screens: vi.fn(async () => [
        { id: "v1", name: "Front", kind: { type: "audience" } },
        { id: "v8", name: "front", kind: { type: "stage" } },
        { id: "v9", name: "band monitor", kind: { type: "stage" } },
      ]),
      // Not there before the package; the third ask after it finds it.
      stageLayouts: vi.fn(async () => (++layoutAsks >= 4 ? [{ id: "sl-band", name: "Band" }] : [])),
      // The theme likewise (the server would leave the Theme row empty before).
      themes: vi.fn(async () => (++themeAsks >= 4 ? [{ id: "th-lower", name: "Lower Third", slides: [{ id: "ts-1", name: "Lower", slide: "s-1" }] }] : [])),
      looks: vi.fn(async () => [{ id: "k1", name: "Worship", revision: "r1", schemaVersion: 1 }]),
      previewLookImport: vi.fn(async () => ({ items: [{ kind: "look", id: "k1", name: "Worship", class: "new" }] })),
      applyLookImport: vi.fn(async (body: unknown) => {
        bodies.push(body);
        return bodies.length === 1
          ? { added: 1, replaced: 0, same: 0, kept: 0, keptBoth: 0, skipped: [] }
          : { added: 0, replaced: 1, same: 0, kept: 0, keptBoth: 0, skipped: [], notes: ["Look “Worship”: made-up note"] };
      }),
    };
    const before = session.conn;
    session.conn = { rest: serverRest } as never;
    try {
      await ppImport.open();
      await ppImport.read();
      await ppImport.pick(ppImport.targets[0]!);
      ppImport.collection = NEW_COLLECTION;
      await ppImport.toItems();
      await ppImport.next();
      await ppImport.pickServer(ppImport.targets[0]!);
      // The stage screen is offered the server's stage screens only; the same name preselected.
      expect(ppImport.lookScreens.map((x) => x.id)).toEqual(["s1", "s9"]);
      expect(ppImport.serverScreens.map((x) => x.id)).toEqual(["v1", "v8", "v9"]);
      expect(ppImport.matched).toEqual({ s1: "v1", s9: "v9" });
      await ppImport.previewLooks();
      expect(deps.serverDocuments).toHaveBeenCalledWith("s1", ["k1"], { s1: "v1", s9: "v9" });
      // The stage theme's layout and the Theme row's theme aren't there yet: the look goes
      // without them first.
      expect(ppImport.later).toEqual({ k1: { stage: [theme], themes: [{ screen: "v1", templateOverride: row }] } });
      expect(bodies[0]).toEqual({ looks: [{ id: "k1", name: "Worship", screens: [{ screen: "v1" }] }], masks: [], program: "proPresenter" });
      // The package (with the stage layout), then the stage theme on the stored look.
      expect(deps.send).toHaveBeenCalled();
      expect(ppImport.step).toBe("report");
      expect(deps.sleep).toHaveBeenCalledTimes(2);
      expect(bodies[1]).toEqual({
        looks: [{ id: "k1", name: "Worship", schemaVersion: 1, stageScreens: [theme], screens: [{ screen: "v1", templateOverride: row }] }],
        masks: [],
        program: "proPresenter",
        conflicts: "replace",
      });
      expect(ppImport.report?.lookNotes).toEqual(["Look “Worship”: made-up note"]);
      expect(ppImport.report?.looks?.[0]).toEqual({ label: "Added", n: 1 });
    } finally {
      session.conn = before;
      (deps.scan as ReturnType<typeof vi.fn>).mockResolvedValue(scan);
    }
  });
});
