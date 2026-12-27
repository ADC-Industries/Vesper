// The setup wizard: its two steps (Library, then Access setup + admin password), "Skip for
// now", the `FinishSetup` body, who sees the wizard and who sees "being set up from", and
// Take over.
// Also: the Remote access tab's link restart ending when the site's service never came back.

import { afterEach, describe, expect, it, vi } from "vitest";
import type { FinishSetup, SiteSetupState, SiteStatus } from "$protocol";
import { RestClient } from "@vesper/client";
import { SetupWizard, canTakeOver, finishBody, heldText, type SetupActions } from "./setup.svelte";
import { SitePageState } from "./sitePage.svelte";
import { setupView, type SiteHost } from "@vesper/client/site";
import { RESTART_MAX_MS } from "../pages/site/remoteAccess";

function actions(over: Partial<SetupActions> = {}) {
  const calls: { named: string[]; finished: FinishSetup[] } = { named: [], finished: [] };
  const a: SetupActions = {
    nameLibrary: async (n) => (calls.named.push(n), true),
    finish: async (b) => (calls.finished.push(b), true),
    ...over,
  };
  return { a, calls };
}

describe("the setup wizard", () => {
  it("names a new library, then finishes with the access setup and the admin password", async () => {
    const { a, calls } = actions();
    const w = new SetupWizard(a, "Main");
    expect(w.step).toBe("library");
    w.collectionName = "  Grace Church  ";
    await w.continueLibrary();
    expect(calls.named).toEqual(["Grace Church"]);
    expect(w.step).toBe("access");
    w.access = "operatorPcs";
    expect(w.problem(false)).toMatch(/choose one/);
    w.password = "blue lantern";
    w.again = "blue lantern";
    expect(await w.finish(false)).toBe(true);
    expect(calls.finished).toEqual([{ access: "operatorPcs", adminPassword: "blue lantern" }]);
    expect(w.done).toBe(true);
    // (The password isn't kept.)
    expect(w.password).toBe("");
  });

  it("skips the library for now; step 2 can't be skipped", async () => {
    const { a, calls } = actions();
    const w = new SetupWizard(a);
    w.skipLibrary();
    expect(w.step).toBe("access");
    expect(calls.named).toEqual([]);
    w.access = "open";
    expect(await w.finish(false)).toBe(true);
    expect(calls.finished).toEqual([{ access: "open" }]);
  });

  it("says what went wrong and stays on the step", async () => {
    const { a } = actions({ nameLibrary: async () => "Only an admin can rename it", finish: async () => "This site is set up already" });
    const w = new SetupWizard(a, "Main");
    await w.continueLibrary();
    expect(w.step).toBe("library");
    expect(w.error).toBe("Only an admin can rename it");
    w.collectionName = "";
    await w.continueLibrary();
    expect(w.error).toMatch(/name/);
    w.skipLibrary();
    w.access = "open";
    expect(await w.finish(true)).toBe(false);
    expect(w.error).toBe("This site is set up already");
    expect(w.done).toBe(false);
  });

  it("builds the FinishSetup body", () => {
    expect(finishBody("open", "", "", false)).toEqual({ access: "open" });
    expect(finishBody("users", "", "", false)).toEqual({ access: "users" });
    // Operator PCs needs the admin password unless one is set already.
    expect(finishBody("operatorPcs", "", "", false)).toMatch(/admin password/);
    expect(finishBody("operatorPcs", "", "", true)).toEqual({ access: "operatorPcs" });
    expect(finishBody("operatorPcs", "short", "short", false)).toMatch(/8 characters/);
    expect(finishBody("operatorPcs", "long enough", "long enougj", false)).toMatch(/differ/);
    expect(finishBody("open", "long enough", "long enough", false)).toEqual({ access: "open", adminPassword: "long enough" });
  });

  it("shows the wizard to the holder, who holds it to everyone else, and nothing once set up", () => {
    const held: SiteSetupState = { setUp: false, youHold: false, holder: { pcId: "pc-2", name: "Stage Laptop" } };
    expect(setupView({ setUp: false, youHold: true })).toBe("wizard");
    expect(setupView(held)).toBe("held");
    expect(setupView({ setUp: true, youHold: true })).toBe("none");
    expect(setupView(null)).toBe("none");
    expect(heldText(held)).toBe("This site is being set up from Stage Laptop.");
    expect(heldText({ holder: { name: "booth-server" } })).toMatch(/on the server machine/);
    expect(heldText({})).toMatch(/first PC that pairs/);
    expect(canTakeOver("admin")).toBe(true);
    expect(canTakeOver("operator")).toBe(false);
    expect(canTakeOver(undefined)).toBe(false);
  });
});

describe("the setup's requests", () => {
  afterEach(() => vi.unstubAllGlobals());

  function page() {
    const asked: { method: string; path: string; body: unknown }[] = [];
    const st = { setup: { setUp: true, youHold: false }, you: { access: "open", signedIn: false, unlocked: false, role: "admin" } } as unknown as SiteStatus;
    vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
      const path = new URL(url).pathname.replace(/^\/api\/v1/, "");
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      asked.push({ method: init?.method ?? "GET", path, body });
      if (path === "/codex/collections/c1" && (init?.method ?? "GET") === "GET")
        return Promise.resolve(new Response(JSON.stringify({ collection: { id: "c1", name: "Main" }, revision: "7" }), { status: 200 }));
      return Promise.resolve(new Response(JSON.stringify(st), { status: 200 }));
    });
    const rest = new RestClient({ baseUrl: "http://192.0.2.10:5555", token: () => null });
    const host: SiteHost = {
      rest: () => rest,
      serverId: () => "srv-1",
      serverName: () => "Booth A",
      has: () => true,
      codex: () => ({ collection: "c1", collectionName: "Main" }) as never,
      siteKey: () => null,
      clientId: () => null,
      notice: () => {},
      confirm: async () => true,
      askText: async () => null,
    };
    return { s: new SitePageState(host), asked };
  }

  it("finishes with POST /site/setup, names the library with If-Match, and takes over", async () => {
    const { s, asked } = page();
    expect(await s.finishSetup({ access: "operatorPcs", adminPassword: "blue lantern" })).toBe(true);
    expect(asked[0]).toEqual({ method: "POST", path: "/site/setup", body: { access: "operatorPcs", adminPassword: "blue lantern" } });
    expect(s.status?.setup.setUp).toBe(true);
    expect(await s.nameLibrary("Grace Church")).toBe(true);
    expect(asked.find((a) => a.method === "PUT")).toEqual({ method: "PUT", path: "/codex/collections/c1", body: { name: "Grace Church" } });
    expect(await s.takeOverSetup()).toBe(true);
    expect(asked.find((a) => a.path === "/site/setup/take-over")).toEqual({ method: "POST", path: "/site/setup/take-over", body: {} });
  });
});

describe("remote access while the site's link restarts (bug run 4 X3-3)", () => {
  afterEach(() => vi.useRealTimers());

  function page() {
    const host: SiteHost = {
      rest: () => null,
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

  it("ends a restart the site's service never came back from, showing why", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    const s = page();
    s.linkRestart = { since: Date.now(), failed: false };
    s.status = { running: false, error: "port 29206 in use" } as unknown as SiteStatus;
    await s.loadRemoteAccess();
    expect(s.linkRestart).toEqual({ since: 1_000_000, failed: true });
    expect(s.problems.remoteAccess).toBeUndefined();
    vi.setSystemTime(1_000_000 + RESTART_MAX_MS);
    await s.loadRemoteAccess();
    expect(s.linkRestart).toBeNull();
    expect(s.problems.remoteAccess).toBe("The site didn't start again: port 29206 in use");
  });
});
