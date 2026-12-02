import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PackageInfo, PackagePreview } from "$protocol";
import { REMEMBERED_PREF, type Transport } from "../server/sendTo";
import { libraryPage } from "./library.svelte";
import { creds } from "./prefs";
import { NEW_COLLECTION, sendTo } from "./sendTo.svelte";
import { shell } from "./shell.svelte";

const A = "a".repeat(64);

const pkg = (id: string, size: number): PackageInfo =>
  ({
    id,
    fileName: "Sunday.vesperplaylist",
    size,
    manifest: { kind: "playlist", source: { id: "c1", name: "Main" }, documents: [], media: [{ name: "m.png", path: `media/${A}/m.png`, sha256: A, size: 5, assets: ["m1"] }] },
  }) as unknown as PackageInfo;

const preview = (items: PackagePreview["items"]): PackagePreview => ({ id: "u1", manifest: pkg("x", 0).manifest, mediaBytes: 0, comparedWith: "col-1", items }) as PackagePreview;

/** The target's answers (by "METHOD path") and what it was sent. */
let target: Record<string, unknown>;
let sentToTarget: { method: string; path: string; body: unknown }[];
let sourceCalls: unknown[];

const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { "Content-Type": "application/json" } });

const sourceRest = {
  url: (p: string) => `http://src/api/v1${p}?token=s`,
  get: vi.fn(),
  request: vi.fn(async (_m: string, _p: string, b: { listOnly?: boolean }) => {
    sourceCalls.push(b);
    return b.listOnly ? pkg("", 0) : pkg("pkg1", 64);
  }),
};

const fakeTransport: Transport = {
  download: async (_u, on) => {
    on(64);
    return new Blob([new Uint8Array(64)]);
  },
  upload: async () => target["UPLOAD"],
};

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("send to", () => {
  beforeEach(() => {
    sentToTarget = [];
    sourceCalls = [];
    target = {
      "GET /api/v1/server": { id: "hall", name: "Hall", version: "0.4.3", siteId: null },
      "GET /api/v1/codex/collections": [
        { collection: { id: "col-1", name: "Hall Songs" }, counts: { presentations: 3, playlists: 1 } },
        { collection: { id: "col-2", name: "Youth" }, counts: { presentations: 0, playlists: 0 } },
      ],
      "POST /api/v1/codex/media/have": { have: [A] },
      UPLOAD: preview([
        { kind: "presentation", id: "s1", name: "River", class: "conflict", defaultChoice: "keepExisting" },
        { kind: "presentation", id: "s2", name: "Morning", class: "sameName", existing: { id: "x2", name: "Morning" }, defaultChoice: "keepBoth" },
        { kind: "presentation", id: "s3", name: "Amber", class: "new" },
      ]),
      "POST /api/v1/codex/package-imports/u1/apply": { collection: "col-1", created: false, added: 1, replaced: 1, same: 0, kept: 0, keptBoth: 1, media: 1, skipped: [] },
    };
    vi.spyOn(creds, "pref").mockImplementation((k: string) => (k === REMEMBERED_PREF ? JSON.stringify([{ id: "hall", name: "Hall", baseUrl: "http://hall:5555" }]) : null));
    vi.spyOn(creds, "token").mockImplementation((id: string) => (id === "hall" ? "key-hall" : null));
    vi.spyOn(libraryPage, "onCodexBox").mockImplementation((fn) => fn(sourceRest as never, { token: () => "s", clientId: null }));
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL, init?: RequestInit) => {
        const u = new URL(String(input));
        const key = `${init?.method ?? "GET"} ${u.pathname}`;
        sentToTarget.push({ method: init?.method ?? "GET", path: u.pathname + u.search, body: init?.body ? JSON.parse(String(init.body)) : undefined });
        if (key in target) return json(target[key]);
        if (key === "GET /api/v1/codex/package-imports/u1") return json(target["UPLOAD"]);
        return json({ error: { code: "notFound", message: "no" } }, 404);
      }),
    );
    sendTo.transport = fakeTransport;
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    shell.reset();
  });

  it("needs a playlist", () => {
    sendTo.open();
    expect(shell.showSendTo).toBe(true);
    expect(sendTo.problem).toMatch(/Open a playlist first/);
  });

  it("picks a server, a collection, sends, asks the conflict (Replace first) and imports there", async () => {
    sendTo.open("p1", "Sunday");
    await vi.waitFor(() => expect(sendTo.scanning).toBe(false));
    expect(sendTo.targets.map((t) => [t.name, t.online])).toEqual([["Hall", true]]);
    await sendTo.pick(sendTo.targets[0]!);
    expect(sendTo.step).toBe("collection");
    expect(sendTo.collections.map((c) => c.collection.name)).toEqual(["Hall Songs", "Youth"]);
    expect(sendTo.collection).toBe("col-1");
    // The target was asked with Oriel's key for it.
    await sendTo.send();
    expect(sourceCalls).toEqual([
      { playlist: "p1", listOnly: true },
      { playlist: "p1", omitMedia: [A] },
    ]);
    expect(sendTo.step).toBe("collisions");
    expect(sendTo.omitted).toBe(1);
    expect(sendTo.ready).toBe(false);
    expect(sendTo.collectionName).toBe("Hall Songs");
    // The conflict answered; the same-name one keeps its default.
    const { choose } = await import("../server/collisions");
    sendTo.collisions = choose(sendTo.collisions!, "replace");
    expect(sendTo.ready).toBe(true);
    await sendTo.apply();
    const apply = sentToTarget.find((r) => r.path.endsWith("/apply"))!;
    expect(apply.body).toEqual({
      collection: "col-1",
      decisions: [
        { kind: "presentation", id: "s1", choice: "replace" },
        { kind: "presentation", id: "s2", choice: "keepBoth" },
      ],
    });
    expect(shell.showSendTo).toBe(false);
  });

  it("goes straight on when nothing needs asking, into a new collection by name", async () => {
    target["UPLOAD"] = preview([{ kind: "presentation", id: "s3", name: "Amber", class: "new" }]);
    sendTo.open("p1", "Sunday");
    await vi.waitFor(() => expect(sendTo.scanning).toBe(false));
    await sendTo.pick(sendTo.targets[0]!);
    sendTo.collection = NEW_COLLECTION;
    sendTo.newName = "From Main";
    await sendTo.send();
    const apply = sentToTarget.find((r) => r.path.endsWith("/apply"))!;
    expect(apply.body).toEqual({ name: "From Main" });
    expect(shell.showSendTo).toBe(false);
  });

  it("shows the target's refusal and drops an upload when the dialog closes", async () => {
    target["POST /api/v1/codex/media/have"] = undefined;
    delete target["POST /api/v1/codex/media/have"];
    sendTo.open("p1", "Sunday");
    await vi.waitFor(() => expect(sendTo.scanning).toBe(false));
    await sendTo.pick(sendTo.targets[0]!);
    await sendTo.send();
    expect(sendTo.step).toBe("collection");
    expect(sendTo.problem).toBe("no");

    // An upload not applied is dropped when Esc closes the dialog.
    target["POST /api/v1/codex/media/have"] = { have: [] };
    await sendTo.send();
    expect(sendTo.step).toBe("collisions");
    shell.closeDialogs();
    await tick();
    expect(sentToTarget.some((r) => r.method === "DELETE" && r.path === "/api/v1/codex/package-imports/u1")).toBe(true);
  });
});
