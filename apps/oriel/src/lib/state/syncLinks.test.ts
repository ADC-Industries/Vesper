import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SiteCodex, SyncLinkInfo } from "$protocol";

// The box's Codex REST client, answered by the test.
const server = vi.hoisted(() => ({
  links: [] as SyncLinkInfo[],
  runFails: false,
}));

const LINK: SyncLinkInfo = {
  id: "l1",
  collection: "c1",
  collectionName: "Chapel Songs",
  serverId: "s",
  serverName: "Main Hall",
  remoteCollection: "c2",
  remoteName: "Main Hall Songs",
  conflicts: [],
};

vi.mock("../server/codex", () => ({
  CodexClient: class {
    async syncLinks() {
      return server.links;
    }
    async createSyncLink() {
      server.links = [LINK];
      return LINK;
    }
    async runSync() {
      if (server.runFails) throw new Error("The site's Codex can't be reached.");
      return { link: LINK, toHere: 0, toThere: 0, trashedHere: 0, trashedThere: 0, failed: [] };
    }
  },
}));
vi.mock("../server/rest", () => ({ RestClient: class {} }));
vi.mock("../server/siteCodexes", () => ({ answeringAddress: async () => null }));
vi.mock("./errors", () => ({ errorText: (e: unknown) => (e instanceof Error ? e.message : String(e)) }));
vi.mock("./library.svelte", () => ({ libraryPage: { load: async () => {} } }));
vi.mock("./session.svelte", () => ({ session: { conn: { rest: {}, pushNotice: () => {} } } }));
vi.mock("./codexes.svelte", () => {
  const codex = (serverId: string, extra: Partial<SiteCodex>): SiteCodex => ({
    serverId,
    name: serverId,
    addresses: [],
    siteServer: false,
    thisServer: false,
    online: true,
    ...extra,
  });
  const own = codex("b", { thisServer: true });
  return { codexes: { current: own, list: [codex("s", { siteServer: true }), own] } };
});

const { syncLinks } = await import("./syncLinks.svelte");

describe("the Library's sync panel", () => {
  beforeEach(() => {
    server.links = [];
    server.runFails = false;
    syncLinks.links = [];
    syncLinks.problem = null;
  });

  it("shows a new link even when its first run fails", async () => {
    server.runFails = true;
    syncLinks.pick = "c2";
    await syncLinks.link("c1");
    expect(syncLinks.problem).toBe("The site's Codex can't be reached.");
    expect(syncLinks.of("c1")?.id).toBe("l1");
    expect(syncLinks.busy).toBe(false);
  });

  it("shows a new link after its first run", async () => {
    syncLinks.pick = "c2";
    await syncLinks.link("c1");
    expect(syncLinks.problem).toBeNull();
    expect(syncLinks.of("c1")?.id).toBe("l1");
  });
});
