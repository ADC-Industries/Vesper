import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DocumentVersions, PackagePreview } from "$protocol";
import { ApiRequestError } from "../server/rest";
import { libraryPage } from "./library.svelte";
import { packages, versionHistory } from "./packages.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { sitePage } from "./site.svelte";

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

function preview(id: string): PackagePreview {
  return { id, manifest: { kind: "collection", source: { name: "Test" } }, mediaBytes: 0, items: [] } as unknown as PackagePreview;
}

const file = (name: string) => new File([new Uint8Array(8)], name);

/** Requests sent ("DELETE /codex/package-imports/u1"), uploads waiting for their answer. */
let sent: string[];
let uploads: { resolve: (r: Response) => void }[];
let request: (method: string, path: string) => Promise<unknown>;
const rest = {
  url: (p: string) => `http://box${p}`,
  sessionHeader: () => ({}),
  get: vi.fn(async (p: string) => (p === "/codex/collections" ? [] : null)),
  request: vi.fn((method: string, path: string) => {
    sent.push(`${method} ${path}`);
    return request(method, path);
  }),
};

/** The upload of the n-th file answers with preview `id`. */
function answer(n: number, id: string) {
  uploads[n]!.resolve(new Response(JSON.stringify(preview(id)), { status: 201 }));
}

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("package dialog", () => {
  beforeEach(() => {
    sent = [];
    uploads = [];
    request = async () => undefined;
    vi.spyOn(libraryPage, "onCodexBox").mockImplementation((fn) => fn(rest as never, { token: () => null, clientId: null }));
    vi.stubGlobal(
      "fetch",
      vi.fn(() => {
        const d = deferred<Response>();
        uploads.push(d);
        return d.promise;
      }),
    );
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    sitePage.status = null;
    shell.reset();
  });

  it("drops an upload not applied when Esc closes the dialog (R8 H08-1)", async () => {
    packages.openImport();
    const chose = packages.choose(file("a.vespercollection"));
    await tick();
    answer(0, "u1");
    await chose;
    expect(packages.preview?.id).toBe("u1");
    shell.closeDialogs();
    expect(sent).toContain("DELETE /codex/package-imports/u1");
    expect(packages.preview).toBeNull();
  });

  it("drops the first upload when a second file is chosen, and one answering after the dialog closed", async () => {
    packages.openImport();
    const one = packages.choose(file("a.vespercollection"));
    await tick();
    answer(0, "u1");
    await one;
    const two = packages.choose(file("b.vespercollection"));
    expect(sent).toContain("DELETE /codex/package-imports/u1");
    await tick();
    // Closed while the second one is still being sent: dropped when it answers, never shown.
    packages.close();
    answer(1, "u2");
    await two;
    expect(sent).toContain("DELETE /codex/package-imports/u2");
    expect(packages.preview).toBeNull();
  });

  it("asks to unlock admin on a 403 and runs it again (R8 H08-2)", async () => {
    const unlock = vi.spyOn(sitePage, "unlockFor").mockResolvedValue(true);
    let n = 0;
    request = async (_m, path) => {
      if (path === "/codex/packages" && n++ === 0) throw new ApiRequestError("forbidden", "the site is locked", 403);
      return { id: "p1", fileName: "x.vespercollection", size: 1, manifest: {} };
    };
    packages.openCollection();
    await packages.make();
    expect(unlock).toHaveBeenCalledTimes(1);
    expect(packages.info?.id).toBe("p1");
    expect(packages.problem).toBeNull();
  });

  it("asks to unlock admin before sending a file on a locked site, and sends nothing when cancelled", async () => {
    sitePage.status = { you: { role: null, access: "operatorPcs" } } as never;
    const unlock = vi.spyOn(sitePage, "unlockFor").mockResolvedValue(false);
    packages.openImport();
    await packages.choose(file("a.vespercollection"));
    expect(unlock).toHaveBeenCalled();
    expect(uploads).toHaveLength(0);
    expect(packages.problem).toMatch(/Unlock/);
  });
});

describe("version history", () => {
  afterEach(() => {
    session.conn = null;
    shell.reset();
  });

  it("shows the history asked for last, whatever answers first (R8 H08-6)", async () => {
    const waiting = new Map<string, (v: DocumentVersions) => void>();
    const get = vi.fn((path: string) => {
      const d = deferred<DocumentVersions>();
      waiting.set(path, d.resolve);
      return d.promise;
    });
    session.conn = { rest: { get } } as never;
    const versions = (id: string) => ({ id, versions: [] }) as unknown as DocumentVersions;
    void versionHistory.open("presentation", "a", "A");
    const b = versionHistory.open("presentation", "b", "B");
    waiting.get("/codex/history/presentation/b")!(versions("b"));
    await b;
    waiting.get("/codex/history/presentation/a")!(versions("a"));
    await tick();
    expect(versionHistory.target?.name).toBe("B");
    expect(versionHistory.list?.id).toBe("b");
  });
});
