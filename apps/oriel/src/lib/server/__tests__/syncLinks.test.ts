import { describe, expect, it } from "vitest";
import type { SiteCodex, SyncLinkInfo } from "$protocol";
import { ago, canSync, conflictText, runSummary, syncLine } from "../syncLinks";

function codex(serverId: string, extra: Partial<SiteCodex> = {}): SiteCodex {
  return { serverId, name: serverId, addresses: [], siteServer: false, thisServer: false, online: true, ...extra };
}

const LINK: SyncLinkInfo = {
  id: "l1",
  collection: "c1",
  collectionName: "Chapel Songs",
  serverId: "s",
  serverName: "Booth A",
  remoteCollection: "c2",
  remoteName: "Main Hall",
  conflicts: [],
};

describe("syncing a collection with the site server's Codex", () => {
  it("is offered on a box's own Codex in a site only", () => {
    const site = codex("s", { siteServer: true });
    expect(canSync(codex("b", { thisServer: true }), [site, codex("b")])).toBe(true);
    expect(canSync(site, [site])).toBe(false);
    expect(canSync(codex("b"), [codex("b")])).toBe(false);
    expect(canSync(null, [site])).toBe(false);
    // A box showing another box's Codex: the server refuses a link there.
    expect(canSync(codex("c"), [site, codex("b", { thisServer: true }), codex("c")])).toBe(false);
  });

  it("says when it last ran, or what kept it", () => {
    const now = Date.parse("2026-12-05T12:00:00Z");
    expect(ago(undefined, now)).toBe("not yet");
    expect(ago("2026-12-05T11:59:40Z", now)).toBe("just now");
    expect(ago("2026-12-05T11:57:00Z", now)).toBe("3 min ago");
    expect(ago("2026-12-05T09:00:00Z", now)).toBe("3 h ago");
    expect(syncLine({ ...LINK, lastRun: "2026-12-05T11:58:00Z" }, now)).toEqual({ text: "Last synced 2 min ago", problem: false });
    expect(syncLine({ ...LINK, problem: "the site's Codex can't be reached" }, now)).toEqual({ text: "Not synced: the site's Codex can't be reached", problem: true });
  });

  it("says whose edit won a conflict and where the other is", () => {
    expect(conflictText({ doc: "presentation/1", name: "Morning Has Come", wonHere: false, at: "" }, "Booth A")).toBe(
      "Morning Has Come: Booth A's edit was newer; the other is in its history.",
    );
    expect(conflictText({ doc: "theme/1", name: "Blue", wonHere: true, copy: "theme/2", at: "" }, "Booth A")).toBe(
      "Blue: this Codex's edit was newer; the other is kept as a “(conflict)” copy.",
    );
  });

  it("sums up a run", () => {
    expect(runSummary({ toHere: 2, toThere: 1, trashedHere: 0, trashedThere: 1, failed: [] }, "Booth A")).toBe("Synced: 2 from Booth A, 1 to Booth A, 1 to the trash.");
    expect(runSummary({ toHere: 0, toThere: 0, trashedHere: 0, trashedThere: 0, failed: ["x"] }, "Booth A")).toBe(
      "Synced: nothing had changed. 1 couldn't be synced; the next run tries again.",
    );
  });
});
