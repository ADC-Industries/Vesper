import { describe, expect, it, vi } from "vitest";
import type { SiteCodex, SiteCodexes } from "$protocol";
import { answeringAddress, codexLine, currentCodex, orderCodexes, rememberedElsewhere } from "../siteCodexes";

const codex = (serverId: string, name: string, extra: Partial<SiteCodex> = {}): SiteCodex => ({
  serverId,
  name,
  addresses: [`http://${serverId}:5555`],
  siteServer: false,
  thisServer: false,
  online: true,
  ...extra,
});

const site = (shown: string | null, ...codexes: SiteCodex[]): SiteCodexes => ({ codexes, servers: [], ...(shown ? { shown } : {}) });

describe("site Codexes", () => {
  it("knows the Codex the library is on: the one the server shows, else its own", () => {
    const s = site("church", codex("box", "Box", { thisServer: true }), codex("church", "Church", { siteServer: true }));
    expect(currentCodex(s)?.name).toBe("Church");
    expect(currentCodex(site(null, codex("box", "Box", { thisServer: true })))?.name).toBe("Box");
    expect(currentCodex(null)).toBeNull();
  });

  it("lists the site server's first, then by name", () => {
    const list = orderCodexes([codex("z", "Zion"), codex("a", "Annex"), codex("c", "Church", { siteServer: true })]);
    expect(list.map((c) => c.name)).toEqual(["Church", "Annex", "Zion"]);
  });

  it("says whose a Codex is and whether it answers", () => {
    expect(codexLine(codex("c", "Church", { siteServer: true }))).toBe("The site's server · c:5555");
    expect(codexLine(codex("l", "Laptop", { addresses: [] }))).toBe("A Vesper in the site");
    expect(codexLine(codex("l", "Laptop", { online: false }))).toBe("A Vesper in the site · away");
  });

  it("offers going back to this computer's choice only when the library is elsewhere and it answers", () => {
    const s = site("church", codex("church", "Church", { siteServer: true }), codex("laptop", "Laptop"), codex("old", "Old", { online: false }));
    expect(rememberedElsewhere(s, "laptop")?.name).toBe("Laptop");
    expect(rememberedElsewhere(s, "church")).toBeNull();
    expect(rememberedElsewhere(s, "old")).toBeNull();
    expect(rememberedElsewhere(s, null)).toBeNull();
  });

  it("uses the first address that answers as that server", async () => {
    const fetch = vi.fn(async (input: string | URL) => {
      const u = String(input);
      if (u.startsWith("http://a")) throw new TypeError("no route");
      const id = u.startsWith("http://b") ? "other" : "laptop";
      return new Response(JSON.stringify({ id, name: "x", version: "1" }), { status: 200, headers: { "Content-Type": "application/json" } });
    });
    const c = { serverId: "laptop", addresses: ["http://a:1", "http://b:1", "http://c:1"] };
    expect(await answeringAddress(c, { fetch: fetch as unknown as typeof globalThis.fetch })).toBe("http://c:1");
    expect(await answeringAddress({ serverId: "laptop", addresses: ["http://a:1"] }, { fetch: fetch as unknown as typeof globalThis.fetch })).toBeNull();
  });
});
