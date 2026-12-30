import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PackageInfo, PackagePreview, SiteCodexes } from "$protocol";
import type { Transport } from "../server/sendTo";
import { codexes } from "./codexes.svelte";
import { libraryPage } from "./library.svelte";
import { NEW_COLLECTION, openFrom } from "./openFrom.svelte";
import { shell } from "./shell.svelte";

const A = "a".repeat(64);

const pkg = (id: string, size: number): PackageInfo =>
  ({
    id,
    fileName: "Main.vespercollection",
    size,
    manifest: { kind: "selection", source: { id: "col-9", name: "Laptop Songs" }, documents: [], media: [{ name: "m.png", path: `media/${A}/m.png`, sha256: A, size: 5, assets: ["m1"] }] },
  }) as unknown as PackageInfo;

const preview = (items: PackagePreview["items"]): PackagePreview => ({ id: "u1", manifest: pkg("x", 0).manifest, mediaBytes: 0, comparedWith: "here-1", items }) as PackagePreview;

const site: SiteCodexes = {
  shown: "church",
  servers: [],
  codexes: [
    { serverId: "church", name: "Church", addresses: ["http://church:5555"], siteServer: true, thisServer: true, online: true },
    { serverId: "laptop", name: "Laptop", addresses: ["http://laptop:5555"], siteServer: false, thisServer: false, online: true },
  ],
};

/** The source Codex's answers (by "METHOD path") and what it was asked. */
let source: Record<string, unknown>;
let sourceCalls: { method: string; path: string; body: unknown }[];
/** What this Codex (the target) was asked. */
let hereCalls: { method: string; path: string; body: unknown }[];

const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { "Content-Type": "application/json" } });

const hereRest = {
  url: (p: string) => `http://church/api/v1${p}`,
  get: vi.fn(async (p: string) => {
    hereCalls.push({ method: "GET", path: p, body: undefined });
    return preview([]);
  }),
  request: vi.fn(async (method: string, path: string, body: unknown) => {
    hereCalls.push({ method, path, body });
    if (path === "/codex/media/have") return { have: [A] };
    if (path.endsWith("/apply")) return { collection: "here-1", created: false, added: 2, replaced: 0, same: 1, kept: 0, keptBoth: 1, media: 1, skipped: [] };
    return {};
  }),
};

let uploaded: PackagePreview;
const fakeTransport: Transport = {
  download: async (_u, on) => {
    on(64);
    return new Blob([new Uint8Array(64)]);
  },
  upload: async () => uploaded,
};

describe("open from", () => {
  beforeEach(() => {
    sourceCalls = [];
    hereCalls = [];
    uploaded = preview([
      { kind: "presentation", id: "p1", name: "Amber", class: "new" },
      { kind: "presentation", id: "p2", name: "Morning", class: "sameName", existing: { id: "x2", name: "Morning" }, defaultChoice: "keepBoth" },
    ]);
    source = {
      "GET /api/v1/server": { id: "laptop", name: "Laptop", version: "0.5.4" },
      "GET /api/v1/codex/collections": [{ collection: { id: "col-9", name: "Laptop Songs" }, counts: { presentations: 2, playlists: 1 } }],
      "GET /api/v1/codex/collections/col-9/items": {
        collection: "col-9",
        presentations: [
          { id: "p1", name: "Amber", place: "Songs" },
          { id: "p2", name: "Morning", place: "Songs" },
        ],
        playlists: [{ id: "l1", name: "Sunday", place: "" }],
      },
    };
    vi.spyOn(codexes, "load").mockImplementation(async () => {
      codexes.site = site;
    });
    libraryPage.collections = [{ collection: { id: "here-1", name: "Church Songs" }, counts: { presentations: 5, playlists: 2 }, active: true } as never];
    vi.spyOn(libraryPage, "onCodexBox").mockImplementation((fn) => fn(hereRest as never, { token: () => "key-church", clientId: null }));
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL, init?: RequestInit) => {
        const u = new URL(String(input));
        const key = `${init?.method ?? "GET"} ${u.pathname}`;
        const body = init?.body ? JSON.parse(String(init.body)) : undefined;
        sourceCalls.push({ method: init?.method ?? "GET", path: u.pathname, body });
        if (key === "POST /api/v1/codex/packages") return json((body as { listOnly?: boolean }).listOnly ? pkg("", 0) : pkg("pkg1", 64), 201);
        if (key in source) return json(source[key]);
        return json({ error: { code: "notFound", message: "no" } }, 404);
      }),
    );
    openFrom.transport = fakeTransport;
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    shell.reset();
    codexes.site = null;
  });

  it("offers the site's other Codexes, copies the picked items here with the import's rules", async () => {
    openFrom.open();
    expect(shell.showOpenFrom).toBe(true);
    await vi.waitFor(() => expect(openFrom.scanning).toBe(false));
    expect(openFrom.sources.map((c) => c.name)).toEqual(["Laptop"]);
    await openFrom.pick(openFrom.sources[0]!);
    expect(openFrom.step).toBe("collection");
    await openFrom.pickCollection(openFrom.collections[0]!);
    expect(openFrom.step).toBe("items");
    expect(openFrom.into).toBe("here-1");
    openFrom.toggle("playlist", "l1");
    openFrom.toggle("presentation", "p2");
    openFrom.toggle("presentation", "p2");
    openFrom.toggle("presentation", "p1");
    expect(openFrom.pickedText).toBe("1 playlist and 1 presentation");
    await openFrom.send();
    // The source packaged the picked items (media this Codex has left out).
    const made = sourceCalls.filter((c) => c.path === "/api/v1/codex/packages").map((c) => c.body);
    expect(made).toEqual([
      { collection: "col-9", items: [{ kind: "playlistNode", id: "l1" }, { kind: "presentation", id: "p1" }], listOnly: true },
      { collection: "col-9", items: [{ kind: "playlistNode", id: "l1" }, { kind: "presentation", id: "p1" }], omitMedia: [A] },
    ]);
    expect(openFrom.step).toBe("collisions");
    expect(openFrom.omitted).toBe(1);
    // A same-name item has its default (keep both): ready, asked before the apply.
    expect(openFrom.ready).toBe(true);
    await openFrom.apply();
    const apply = hereCalls.find((c) => c.path.endsWith("/apply"))!;
    expect(apply.body).toMatchObject({ collection: "here-1" });
    expect(shell.showOpenFrom).toBe(false);
  });

  it("goes into a new collection named after the source's by default", async () => {
    openFrom.open();
    await vi.waitFor(() => expect(openFrom.scanning).toBe(false));
    await openFrom.pick(openFrom.sources[0]!);
    await openFrom.pickCollection(openFrom.collections[0]!);
    openFrom.into = NEW_COLLECTION;
    expect(openFrom.intoName).toBe("Laptop Songs");
    openFrom.back();
    expect(openFrom.step).toBe("collection");
    openFrom.back();
    expect(openFrom.step).toBe("source");
  });

  it("says when the other Codex doesn't answer", async () => {
    source["GET /api/v1/server"] = { id: "someone-else", name: "X", version: "1" };
    openFrom.open();
    await vi.waitFor(() => expect(openFrom.scanning).toBe(false));
    await openFrom.pick(openFrom.sources[0]!);
    expect(openFrom.step).toBe("source");
    expect(openFrom.problem).toMatch(/Laptop didn't answer/);
  });
});
