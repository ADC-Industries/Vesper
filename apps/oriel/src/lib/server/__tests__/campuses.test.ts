import { describe, expect, it, vi } from "vitest";
import type { RestClient } from "@vesper/client";
import { CampusesClient } from "../campuses";

function client() {
  const calls: { method: string; path: string; body?: unknown }[] = [];
  const rest = {
    get: vi.fn(async (p: string, q?: unknown) => {
      calls.push({ method: "GET", path: p, body: q });
      return {};
    }),
    request: vi.fn(async (m: string, p: string, b?: unknown) => {
      calls.push({ method: m, path: p, body: b });
      return {};
    }),
  } as unknown as RestClient;
  return { c: new CampusesClient(rest), calls };
}

describe("CampusesClient", () => {
  it("reads and saves the sharing settings, takes a shared collection", async () => {
    const { c, calls } = client();
    await c.sharing();
    const settings = { enabled: true, place: { kind: "folder" as const, path: "/mnt/share" }, campusName: "North", keepFiles: "all" as const, syncMaxMb: 1024, collections: [], acceptDeletesEverywhere: true };
    await c.setSharing(settings);
    await c.attach({ set: "s1", mode: "take" });
    expect(calls).toEqual([
      { method: "GET", path: "/codex/library/sharing", body: undefined },
      { method: "PUT", path: "/codex/library/sharing", body: settings },
      { method: "POST", path: "/codex/library/sharing/attach", body: { set: "s1", mode: "take" } },
    ]);
  });

  it("asks whether a playlist's media are ready and fetches them", async () => {
    const { c, calls } = client();
    await c.ready({ playlist: "p1" });
    await c.fetchNow({ playlist: "p1", items: [] });
    expect(calls).toEqual([
      { method: "GET", path: "/codex/library/ready", body: { playlist: "p1" } },
      { method: "POST", path: "/codex/library/fetch", body: { playlist: "p1", items: [] } },
    ]);
  });
});
