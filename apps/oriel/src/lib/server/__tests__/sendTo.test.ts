import { describe, expect, it, vi } from "vitest";
import type { PackageInfo, PackagePreview } from "$protocol";
import type { ListedServer } from "../../connectList";
import { PackagesClient } from "../packages";
import { ApiRequestError, type RestClient } from "../rest";
import { hostOf, isCancel, progressFraction, readRemembered, remember, sendPackage, sendTargets, stageText, type SendProgress, type Transport } from "../sendTo";

const A = "a".repeat(64);
const B = "b".repeat(64);

function info(id: string, size: number, shas: string[]): PackageInfo {
  return {
    id,
    fileName: "Sunday.vesperplaylist",
    size,
    manifest: {
      format: "vesper-package",
      version: 1,
      kind: "playlist",
      createdAt: "2026-12-01T10:00:00Z",
      source: { id: "c1", name: "Main", server: "", serverVersion: "" },
      playlist: "p1",
      playlistName: "Sunday",
      documents: [],
      media: shas.map((s, i) => ({ name: `m${i}.png`, path: `media/${s}/m${i}.png`, sha256: s, size: 10, assets: [`a${i}`] })),
    },
  };
}

const preview = (id: string, comparedWith?: string): PackagePreview =>
  ({ id, manifest: info("x", 0, []).manifest, mediaBytes: 0, items: [], ...(comparedWith ? { comparedWith } : {}) }) as PackagePreview;

/** A PackagesClient over a fake RestClient that records its calls. */
function client(base: string, answer: (method: string, path: string, body?: unknown) => unknown) {
  const calls: { method: string; path: string; body?: unknown }[] = [];
  const rest = {
    url: (p: string, _q = {}, token = false) => `${base}/api/v1${p}${token ? "?token=k" : ""}`,
    get: vi.fn(async (p: string, q?: unknown) => {
      calls.push({ method: "GET", path: p, body: q });
      return answer("GET", p, q);
    }),
    request: vi.fn(async (m: string, p: string, b?: unknown) => {
      calls.push({ method: m, path: p, body: b });
      return answer(m, p, b);
    }),
  } as unknown as RestClient;
  return { c: new PackagesClient(rest), calls };
}

function transport(over: Partial<Transport> = {}) {
  const t = {
    downloads: [] as string[],
    uploads: [] as { url: string; headers: Record<string, string>; size: number }[],
    download: vi.fn(async (url: string, on: (d: number) => void) => {
      t.downloads.push(url);
      on(50);
      on(100);
      return new Blob([new Uint8Array(100)]);
    }),
    upload: vi.fn(async (url: string, headers: Record<string, string>, body: Blob, on: (d: number) => void) => {
      t.uploads.push({ url, headers, size: body.size });
      on(100);
      return preview("u1");
    }),
    ...over,
  };
  return t;
}

describe("send to: targets", () => {
  const s = (id: string, name: string, extra: Partial<ListedServer> = {}): ListedServer => ({ id, name, baseUrl: `http://${id}:5555`, version: "0.4", ...extra });

  it("lists the linked and remembered servers once, but not this one, its Codex box or its site's", () => {
    const linked = [s("hall", "Hall"), s("here", "Here"), s("box", "Codex box"), s("annex", "Annex", { siteId: "site-1" }), s("old", "Old", { remembered: true })];
    const remembered = [
      { id: "chapel", name: "Chapel", baseUrl: "http://chapel:5555" },
      { id: "hall", name: "Hall (saved)", baseUrl: "http://hall:5555" },
    ];
    const t = sendTargets(linked, remembered, new Set(["chapel"]), { ids: ["here", "box", null], siteId: "site-1" });
    expect(t.map((x) => [x.id, x.online])).toEqual([
      ["chapel", true],
      ["hall", true],
      ["old", false],
    ]);
    expect(t.find((x) => x.id === "hall")!.name).toBe("Hall");
    expect(hostOf("http://10.0.0.5:5555")).toBe("10.0.0.5:5555");
    expect(hostOf(null)).toBe("no address");
  });

  it("lists the site's other Codexes, and leaves out the site's boxes that show the site server's", () => {
    const codex = (serverId: string, name: string, extra = {}) => ({ serverId, name, addresses: [`http://${serverId}:5555`], siteServer: false, thisServer: false, online: true, ...extra });
    const linked = [s("laptop", "Laptop", { siteId: "site-1" }), s("annex", "Annex", { siteId: "site-1" }), s("hall", "Hall")];
    const t = sendTargets(linked, [], new Set(), {
      ids: ["here"],
      siteId: "site-1",
      siteCodexes: [codex("church", "Church", { siteServer: true }), codex("laptop", "Laptop"), codex("here", "Here", { thisServer: true }), codex("gone", "Gone", { online: false })],
    });
    expect(t.map((x) => [x.id, x.online])).toEqual([
      ["church", true],
      ["hall", true],
      ["laptop", true],
      ["gone", false],
    ]);
    expect(t.find((x) => x.id === "church")).toMatchObject({ baseUrl: "http://church:5555", siteId: "site-1" });
  });

  it("remembers targets added by address (newest first, once)", () => {
    expect(readRemembered(null)).toEqual([]);
    expect(readRemembered("not json")).toEqual([]);
    expect(readRemembered(JSON.stringify([{ id: "a", name: "A", baseUrl: "http://a" }, { id: 3 }]))).toEqual([{ id: "a", name: "A", baseUrl: "http://a" }]);
    const one = remember([], { id: "a", name: "A", baseUrl: "http://a" });
    const two = remember(one, { id: "b", name: "B", baseUrl: "http://b" });
    expect(remember(two, { id: "a", name: "A2", baseUrl: "http://a" }).map((x) => x.name)).toEqual(["A2", "B"]);
  });
});

describe("send to: the transfer", () => {
  it("lists, asks the target, packages without what it has, moves the file and previews it against the collection", async () => {
    const source = client("http://src", (m, p, b) => {
      if (m === "POST" && p === "/codex/packages") return (b as { listOnly?: boolean }).listOnly ? info("", 0, [A, B, A]) : info("pkg1", 100, [A, B]);
      return null;
    });
    const target = client("http://dst", (m, p) => {
      if (p === "/codex/media/have") return { have: [A] };
      if (m === "GET" && p.startsWith("/codex/package-imports/")) return preview("u1", "col-9");
      return null;
    });
    const t = transport();
    const seen: SendProgress[] = [];
    const r = await sendPackage({
      source: source.c,
      sourceCollection: "c1",
      playlist: "p1",
      target: target.c,
      targetToken: "key-dst",
      collection: "col-9",
      transport: t,
      onProgress: (p) => seen.push(p),
      signal: new AbortController().signal,
    });
    expect(source.calls.map((c) => c.body)).toEqual([
      { collection: "c1", playlist: "p1", listOnly: true },
      { collection: "c1", playlist: "p1", omitMedia: [A] },
    ]);
    // Each hash asked once.
    expect(target.calls[0]).toEqual({ method: "POST", path: "/codex/media/have", body: { sha256s: [A, B] } });
    expect(t.downloads).toEqual(["http://src/api/v1/codex/packages/pkg1/file?token=k"]);
    expect(t.uploads).toEqual([
      { url: "http://dst/api/v1/codex/package-imports", headers: { "Content-Type": "application/octet-stream", Accept: "application/json", Authorization: "Bearer key-dst" }, size: 100 },
    ]);
    expect(target.calls.at(-1)).toEqual({ method: "GET", path: "/codex/package-imports/u1", body: { collection: "col-9" } });
    expect(r.preview.comparedWith).toBe("col-9");
    expect(r.omitted).toBe(1);
    expect(seen.map((p) => p.stage)).toEqual(["listing", "asking", "packaging", "downloading", "downloading", "downloading", "uploading", "uploading", "checking"]);
    expect(seen.find((p) => p.stage === "downloading" && p.done === 50)).toEqual({ stage: "downloading", done: 50, total: 100 });
  });

  it("asks nothing and omits nothing for a playlist without media; a new collection isn't compared", async () => {
    const source = client("http://src", (_m, _p, b) => ((b as { listOnly?: boolean }).listOnly ? info("", 0, []) : info("pkg2", 10, [])));
    const target = client("http://dst", () => null);
    const r = await sendPackage({
      source: source.c,
      sourceCollection: null,
      playlist: "p1",
      target: target.c,
      targetToken: null,
      collection: null,
      transport: transport(),
      onProgress: () => {},
      signal: new AbortController().signal,
    });
    expect(source.calls[1]!.body).toEqual({ playlist: "p1" });
    expect(target.calls).toEqual([]);
    expect(r.omitted).toBe(0);
  });

  it("a cancel during the upload drops what reached the target", async () => {
    const ctl = new AbortController();
    const source = client("http://src", (_m, _p, b) => ((b as { listOnly?: boolean }).listOnly ? info("", 0, []) : info("pkg3", 10, [])));
    const target = client("http://dst", () => null);
    const t = transport({
      upload: vi.fn(async () => {
        ctl.abort();
        return preview("u7");
      }),
    });
    const e = await sendPackage({
      source: source.c,
      sourceCollection: null,
      playlist: "p1",
      target: target.c,
      targetToken: null,
      collection: "c",
      transport: t,
      onProgress: () => {},
      signal: ctl.signal,
    }).catch((x: unknown) => x);
    expect(isCancel(e)).toBe(true);
    expect(target.calls).toContainEqual({ method: "DELETE", path: "/codex/package-imports/u7", body: undefined });
  });

  it("passes the target's refusal on (the role it needs)", async () => {
    const source = client("http://src", () => info("", 0, [A]));
    const refusal = new ApiRequestError("forbidden", "Importing packages on this Codex needs the operator role (you are a site viewer)", 403);
    const target = client("http://dst", () => {
      throw refusal;
    });
    const e = await sendPackage({
      source: source.c,
      sourceCollection: null,
      playlist: "p1",
      target: target.c,
      targetToken: "k",
      collection: null,
      transport: transport(),
      onProgress: () => {},
      signal: new AbortController().signal,
    }).catch((x: unknown) => x);
    expect(e).toBe(refusal);
    expect(isCancel(e)).toBe(false);
  });

  it("words and measures each stage", () => {
    expect(stageText({ stage: "downloading", done: 0, total: 1 }, "Main", "Hall")).toBe("Fetching from Main…");
    expect(stageText({ stage: "uploading", done: 0, total: 1 }, "Main", "Hall")).toBe("Sending to Hall…");
    expect(progressFraction({ stage: "listing", done: 0, total: 0 })).toBe(0);
    expect(progressFraction({ stage: "downloading", done: 50, total: 100 })).toBe(0.25);
    expect(progressFraction({ stage: "uploading", done: 100, total: 100 })).toBe(1);
  });
});
