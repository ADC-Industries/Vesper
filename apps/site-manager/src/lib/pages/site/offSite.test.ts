import { afterEach, describe, expect, it, vi } from "vitest";
import type { OffSiteJoinMade, RemoteAccess } from "$protocol";
import { RestClient } from "@vesper/client";
import { offSiteBlocked, offSiteLine } from "./offSite";
import { SitePageState } from "../../site/sitePage.svelte";
import type { SiteHost } from "@vesper/client/site";

const ra = (running: boolean, publicUrls: string[]) => ({ status: { running, publicUrls } }) as unknown as RemoteAccess;

describe("off-site join tokens", () => {
  it("need the link and a public address", () => {
    expect(offSiteBlocked(null)).toMatch(/can't be read/);
    expect(offSiteBlocked(ra(false, []))).toMatch(/link isn't running/);
    expect(offSiteBlocked(ra(true, []))).toMatch(/^Set up remote access first/);
    expect(offSiteBlocked(ra(true, ["idn://site.example.invalid:29206"]))).toBeNull();
  });
  it("say each token's state with its end", () => {
    const now = Date.parse("2026-12-16T12:00:00Z");
    const base = { id: "t1", createdAt: "2026-12-16T11:00:00Z", expiresAt: "2026-12-16T13:00:00Z" };
    const w = offSiteLine({ ...base, name: "Youth Room PC", state: "waiting" }, now);
    expect(w.text).toMatch(/^“Youth Room PC” · unused · ends Today /);
    expect(offSiteLine({ ...base, state: "used", usedBy: "ab12" }, now)).toEqual({ text: "Any name · used: a machine joined with it", status: "ok" });
    expect(offSiteLine({ ...base, state: "expired" }, now).status).toBe("off");
    const a = offSiteLine({ ...base, name: "Youth Room PC", state: "asking", usedBy: "ab12" }, now);
    expect(a).toEqual({ text: "“Youth Room PC” · a machine asks to join with it: approve or deny it under PCs", status: "warn" });
    expect(offSiteLine({ ...base, state: "refused", usedBy: "ab12" }, now)).toEqual({ text: "Any name · the machine that asked with it was refused", status: "off" });
  });
});

describe("a new off-site join token (bug run 5)", () => {
  afterEach(() => vi.unstubAllGlobals());

  const made = { token: "IDNJ1-synthetic", qrSvg: "<svg></svg>", join: { id: "t1", createdAt: "2026-12-16T11:00:00Z", expiresAt: "2026-12-16T13:00:00Z", state: "waiting" } } as unknown as OffSiteJoinMade;
  function page(rest: RestClient | null): SitePageState {
    const host: SiteHost = {
      rest: () => rest,
      serverId: () => "srv-1",
      serverName: () => "Booth A",
      has: () => true,
      codex: () => null,
      siteKey: () => null,
      clientId: () => null,
      notice: () => {},
      confirm: async () => true,
      askText: async () => null,
    };
    return new SitePageState(host);
  }

  it("is gone once the PC is locked again, so the next unlock never shows it", async () => {
    vi.stubGlobal("fetch", () => Promise.resolve(new Response("{}", { status: 200 })));
    const s = page(new RestClient({ baseUrl: "http://192.0.2.10:5555", token: () => null }));
    s.madeOffSite = made;
    await s.lock();
    expect(s.madeOffSite).toBeNull();
    // Also with no connection to lock.
    const off = page(null);
    off.madeOffSite = made;
    await off.lock();
    expect(off.madeOffSite).toBeNull();
  });
});
