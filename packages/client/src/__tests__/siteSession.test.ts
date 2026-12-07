import { describe, expect, it } from "vitest";
import type { SiteSession } from "$protocol";
import { RestClient } from "../rest";
import { Connection } from "../connection";
import { WindowSessions, elevated, roleText, sessionChangeText } from "../siteSession";

const BASE = "http://192.0.2.5:5555";
const locked: SiteSession = { access: "operatorPcs", role: "operator", signedIn: false, unlocked: false };
const unlocked: SiteSession = { access: "operatorPcs", role: "admin", signedIn: false, unlocked: true, unlockSecondsLeft: 1800 };

/** A fetch that records each request's headers and answers `{}`. */
function recorder() {
  const seen: Record<string, string>[] = [];
  const fetch = (async (_url: string, init: RequestInit) => {
    seen.push({ ...(init.headers as Record<string, string>) });
    return new Response("{}", { status: 200 });
  }) as unknown as typeof globalThis.fetch;
  return { seen, fetch };
}

describe("the window's site session", () => {
  it("keeps the token an unlock answered, per server, and drops it on lock", () => {
    const w = new WindowSessions();
    expect(w.get("srv")).toBeNull();
    w.started("srv", { ...unlocked, session: "s-1" });
    expect(w.get("srv")).toBe("s-1");
    expect(w.get("other")).toBeNull();
    expect(w.get(null)).toBeNull();
    w.drop("srv");
    expect(w.get("srv")).toBeNull();
  });

  it("drops a token whose session ended at the server and says what this window is now", () => {
    const w = new WindowSessions();
    w.started("srv", { ...unlocked, session: "s-1" });
    // Still unlocked: kept, nothing to say.
    expect(w.update("srv", unlocked)).toBeNull();
    expect(w.get("srv")).toBe("s-1");
    // Idle for 30 minutes (or a restart): locked again.
    expect(w.update("srv", locked)).toBe("Admin is locked again in this window: it acts as Operator now.");
    expect(w.get("srv")).toBeNull();
    expect(w.update("srv", locked)).toBeNull();
  });

  it("a lock made here is not told again; a sign-out at users is", () => {
    const w = new WindowSessions();
    w.started("srv", { ...unlocked, session: "s-1" });
    w.drop("srv");
    expect(w.update("srv", locked)).toBeNull();
    const signedIn: SiteSession = { access: "users", user: "pat.admin", role: "admin", userRole: "admin", signedIn: true, unlocked: false };
    w.started("srv", { ...signedIn, session: "s-2" });
    expect(w.update("srv", { access: "users", role: "viewer", signedIn: false, unlocked: false })).toBe("pat.admin is signed out in this window: it acts as view only now.");
    expect(w.get("srv")).toBeNull();
  });

  it("words: roles, elevation, the access setup changing", () => {
    expect(roleText("admin")).toBe("Admin");
    expect(roleText("viewer")).toBe("view only");
    expect(roleText(undefined)).toBe("view only");
    expect(elevated(unlocked)).toBe(true);
    expect(elevated(locked)).toBe(false);
    expect(sessionChangeText(null, locked)).toBeNull();
    expect(sessionChangeText({ access: "open", role: "admin", signedIn: false, unlocked: false }, locked)).toBe(
      "The site's access setup changed: this window acts as Operator now.",
    );
  });

  it("REST requests carry X-Vesper-Session only while the window holds a session", async () => {
    const w = new WindowSessions();
    const r = recorder();
    const rest = new RestClient({ baseUrl: BASE, token: () => "idn1.key", session: () => w.get("srv"), fetch: r.fetch });
    await rest.get("/site/session");
    w.started("srv", { ...unlocked, session: "s-9" });
    await rest.get("/site/session");
    expect(rest.sessionHeader()).toEqual({ "X-Vesper-Session": "s-9" });
    w.drop("srv");
    await rest.get("/site/session");
    expect(r.seen.map((h) => h["X-Vesper-Session"] ?? null)).toEqual([null, "s-9", null]);
    expect(r.seen.every((h) => h.Authorization === "Bearer idn1.key")).toBe(true);
    expect(rest.sessionHeader()).toEqual({});
  });

  it("a connection's REST client sends the session it is given; the WebSocket URL never has it", async () => {
    const r = recorder();
    const conn = new Connection({ baseUrl: BASE, clientName: "Vesper Oriel", appName: "Oriel", token: "idn1.key", session: () => "s-3", fetch: r.fetch, heartbeatMs: 0 });
    await conn.rest.get("/site");
    expect(r.seen[0]?.["X-Vesper-Session"]).toBe("s-3");
    expect(conn.rest.wsUrl(1)).not.toContain("s-3");
  });
});
