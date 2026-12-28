// Site Manager: how it starts in a browser (the server machine itself is admin without pairing; any
// other browser pairs), its pages and addresses, and the server machine's actions.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LauncherProduct, ServerInfo, ServerMachineStatus, SiteSession, SiteStatus } from "$protocol";
import { creds } from "../lib/creds";
import type { KVStore } from "@vesper/client";
import { AppState } from "./app.svelte";
import { NAV, hashOf, pageFromHash, pageName, startPage, visibleNav, type NavFacts } from "./nav";

const SITE = "00112233aabbccdd";
const ORIGIN = "http://192.0.2.10:5555";
const SERVER: ServerInfo = { id: "srv-1", name: "Booth A", version: "0.5.0", protocolVersion: 1, capabilities: ["site", "codex", "updates"], auth: "unpaired", siteId: SITE };

/** A synthetic site key (signature not checked by the client) naming the site. */
function keyFor(sub: string): string {
  const b64 = (v: string) => btoa(v).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  return `idn1.${b64(JSON.stringify({ v: 1, site: SITE, sub }))}.${b64("x".repeat(64))}`;
}
const KEY = keyFor("pc-browser");

function memStore(): KVStore {
  const kv = new Map<string, string>();
  return { getItem: (k) => kv.get(k) ?? null, setItem: (k, v) => void kv.set(k, v), removeItem: (k) => void kv.delete(k) };
}
const json = (status: number, v: unknown) => new Response(v === undefined ? "" : JSON.stringify(v), { status });

const you = (over: Partial<SiteSession> = {}): SiteSession => ({ access: "operatorPcs", signedIn: false, unlocked: false, role: "operator", pc: { id: "pc-1", name: "Office Browser", role: "operator" }, ...over });
const status = (over: Partial<SiteStatus> = {}): SiteStatus =>
  ({
    name: "Grace Site",
    nameSet: true,
    enabled: true,
    running: true,
    joinMode: "code_or_approval",
    pairingOpen: false,
    you: you(),
    revision: "r1",
    membership: { state: "none" },
    idnNode: { mode: "hosted" },
    setup: { setUp: true, youHold: false },
    ...over,
  }) as SiteStatus;

/**
 * A fake server at ORIGIN: `GET /server` is `local` for a request without a key when `local`,
 * `paired` with KEY, else `unpaired`; `POST /pair` with code 604217 answers KEY. Records the
 * requests.
 */
function server(opts: { local?: boolean; site?: SiteStatus; machine?: ServerMachineStatus } = {}) {
  const asked: { method: string; path: string; auth: string | null; body: unknown }[] = [];
  // (The events socket: never opens here.)
  vi.stubGlobal(
    "WebSocket",
    class {
      onopen = null;
      onclose = null;
      onmessage = null;
      onerror = null;
      readyState = 0;
      binaryType = "blob";
      send() {}
      close() {}
    },
  );
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const u = new URL(url);
    const path = u.pathname.replace(/^\/api\/v1/, "");
    const auth = new Headers(init?.headers).get("Authorization");
    const body = init?.body ? JSON.parse(String(init.body)) : undefined;
    const method = init?.method ?? "GET";
    asked.push({ method, path, auth, body });
    if (u.origin !== ORIGIN) return Promise.reject(new Error("another origin"));
    if (path === "/server") return Promise.resolve(json(200, { ...SERVER, auth: auth === `Bearer ${KEY}` ? "paired" : !auth && opts.local ? "local" : "unpaired" }));
    if (path === "/pair" && method === "POST") return Promise.resolve(body.code === "604217" ? json(200, { token: KEY, clientId: "k9", pcId: "pc-1", role: "operator" }) : json(401, { error: { code: "unauthorized", message: "wrong code" } }));
    if (path === "/site") return Promise.resolve(json(200, opts.site ?? status()));
    if (path === "/server-machine" && method === "GET") return Promise.resolve(json(200, opts.machine ?? { reachable: false, problem: "no Launcher" }));
    if (path === "/server-machine/actions") return Promise.resolve(json(202, opts.machine));
    if (path === "/codex") return Promise.resolve(json(200, { collection: "c1", collectionName: "Main", role: "host", collections: 1, documents: 0 }));
    return Promise.resolve(json(200, []));
  });
  return asked;
}

describe("Site Manager in a browser", () => {
  let saved: unknown;
  let app: AppState | null = null;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
  });
  afterEach(() => {
    app?.stop();
    app = null;
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  it("as the site's admin without pairing in a browser on the server machine", async () => {
    const asked = server({ local: true });
    app = new AppState(ORIGIN, 60_000);
    await app.boot("#/pcs");
    expect(app.phase).toBe("ready");
    expect(app.local).toBe(true);
    expect(app.link.pairing).toBeNull();
    expect(app.page).toBe("pcs");
    // Never a pairing request, and no key sent.
    expect(asked.some((a) => a.path === "/pair")).toBe(false);
    expect(asked.every((a) => a.auth === null)).toBe(true);
    expect(app.siteKey()).toBeNull();
  });

  it("pairs a browser elsewhere with the server's code, then uses its key", async () => {
    const asked = server();
    app = new AppState(ORIGIN, 60_000);
    await app.boot();
    expect(app.phase).toBe("pair");
    expect(app.local).toBe(false);
    await app.pair("604 217".replace(/\s/g, ""));
    expect(app.phase).toBe("ready");
    expect(app.local).toBe(false);
    const pair = asked.find((a) => a.path === "/pair");
    expect(pair?.body).toMatchObject({ code: "604217", browser: true });
    // From now on requests carry the browser's key; the next start uses it without pairing.
    await app.site.loadStatus();
    expect(asked.at(-1)?.auth).toBe(`Bearer ${KEY}`);
    app.stop();
    const again = new AppState(ORIGIN, 60_000);
    await again.boot();
    expect(again.phase).toBe("ready");
    again.stop();
  });

  it("stays on the pairing page after a wrong code, saying so", async () => {
    server();
    app = new AppState(ORIGIN, 60_000);
    await app.boot();
    await app.pair("111111");
    expect(app.phase).toBe("pair");
    expect(app.link.connectError).toMatch(/code is not right/);
  });

  it("opens Setup while the site isn't set up, unless a page was asked for", async () => {
    server({ local: true, site: status({ setup: { setUp: false, youHold: true } }) });
    app = new AppState(ORIGIN, 60_000);
    await app.boot();
    await vi.waitFor(() => expect(app?.page).toBe("setup"));
  });

  it("says when the server can't be reached", async () => {
    vi.stubGlobal("fetch", () => Promise.reject(new TypeError("unreachable")));
    app = new AppState(ORIGIN, 60_000);
    await app.boot();
    expect(app.phase).toBe("unreachable");
    expect(app.link.connectError).toMatch(/Could not reach/);
  });
});

describe("Site Manager's pages", () => {
  const facts = (over: Partial<NavFacts> = {}): NavFacts => ({ setup: "none", has: () => true, siteServer: true, ...over });
  const ids = (f: NavFacts) => visibleNav(f).flatMap((g) => g.items.map((i) => i.id));

  it("are in three groups, each at its own address", () => {
    expect(NAV.map((g) => g.name)).toEqual(["Site", "Library", "System"]);
    expect(NAV[0]!.items.map((i) => i.id)).toEqual(["overview", "setup", "devices", "pcs", "codes", "join", "users", "security"]);
    expect(NAV[1]!.items.map((i) => i.id)).toEqual(["codex", "collections", "backups", "cloud"]);
    expect(NAV[2]!.items.map((i) => i.id)).toEqual(["updates", "remote", "machine", "outputs", "hardware", "logs"]);
    for (const g of NAV) for (const i of g.items) expect(pageFromHash(hashOf(i.id))).toBe(i.id);
    expect(pageFromHash("")).toBeNull();
    expect(pageFromHash("#/")).toBeNull();
    expect(pageFromHash("#/nope")).toBeNull();
    expect(pageFromHash("#/pcs/extra")).toBe("pcs");
    expect(pageName("hardware")).toBe("Storage, GPU & network");
  });

  it("list Setup only while the site isn't set up", () => {
    expect(ids(facts())).not.toContain("setup");
    expect(ids(facts({ setup: "wizard" }))).toContain("setup");
    expect(ids(facts({ setup: "held" }))).toContain("setup");
  });

  it("show a page only where the server has it", () => {
    const old = ids(facts({ has: (c) => c !== "codex" && c !== "updates" }));
    for (const p of ["codex", "collections", "backups", "updates"]) expect(old).not.toContain(p);
    expect(old).toContain("machine");
    // A server in another server's site: the copies and remote access are that server's.
    const member = ids(facts({ siteServer: false }));
    expect(member).not.toContain("cloud");
    expect(member).not.toContain("remote");
    expect(member).toContain("codex");
    // No group without a page.
    expect(visibleNav(facts({ has: () => false, siteServer: false })).map((g) => g.name)).toEqual(["Site", "System"]);
  });

  it("start on the page asked for, else Setup while not set up, else Overview", () => {
    expect(startPage("logs", facts({ setup: "wizard" }))).toBe("logs");
    expect(startPage(null, facts({ setup: "wizard" }))).toBe("setup");
    expect(startPage(null, facts({ setup: "held" }))).toBe("setup");
    expect(startPage(null, facts())).toBe("overview");
    expect(startPage("setup", facts())).toBe("overview");
    expect(startPage("updates", facts({ has: () => false }))).toBe("overview");
  });
});

describe("the desktop app", () => {
  it("starts on the connect screen, keeps a link's page for when it is connected", async () => {
    const app = new AppState(null, 60_000);
    vi.spyOn(app.link, "fromLauncher").mockResolvedValue(undefined as never);
    const connect = vi.spyOn(app.link, "connect").mockResolvedValue(undefined as never);
    await app.boot();
    expect(app.phase).toBe("connect");
    expect(await app.followLink("vesper-site-manager://updates?server=192.0.2.10:5555")).toBe(true);
    expect(connect).toHaveBeenCalledWith("192.0.2.10:5555", true);
    expect(await app.followLink("vesper-oriel://open")).toBe(false);
    app.stop();
  });
});

describe("the server machine's actions", () => {
  const product = (over: Partial<LauncherProduct>): LauncherProduct => ({ product: "vesper", name: "Vesper", version: "0.5.0", state: "running", restarts: 0, ...over });
  const machine = (products: LauncherProduct[]): ServerMachineStatus => ({
    reachable: true,
    launcher: { machineId: "m-1", machineName: "booth-server", launcherVersion: "0.5.0", platform: "linux-x86_64", roles: ["siteManager"], products, health: { cpus: 8, gpus: [] } },
  });
  let saved: unknown;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
  });
  afterEach(() => {
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  async function ready(local: boolean, m: ServerMachineStatus, role: "admin" | "operator" = "admin") {
    const asked = server({ local, machine: m, site: status({ you: you({ role, access: local ? "open" : "operatorPcs" }) }) });
    const app = new AppState(ORIGIN, 60_000);
    await app.boot("#/machine");
    if (!local) await app.pair("604217");
    await app.site.loadStatus();
    await app.machine.load();
    return { app, asked };
  }

  it("offers Uninstall of the Vesper server only in a browser on the server machine", async () => {
    const m = machine([product({}), product({ product: "vesper-oriel", name: "Vesper Oriel", state: "installed" })]);
    const remote = await ready(false, m);
    const uninstall = (a: AppState, p: string) => a.machine.actions().products.find((x) => x.product === p)!.actions.find((x) => x.action.type === "uninstall")!;
    expect(uninstall(remote.app, "vesper").disabled).toMatch(/Only on the server machine/);
    expect(uninstall(remote.app, "vesper-oriel").disabled).toBeNull();
    // Refused without asking anything of the server.
    expect(await remote.app.machine.run(uninstall(remote.app, "vesper"))).toBe(false);
    expect(remote.asked.some((a) => a.path === "/server-machine/actions")).toBe(false);
    remote.app.stop();

    // (A browser on the server machine that never paired.)
    (creds as unknown as { kv: unknown }).kv = memStore();
    const local = await ready(true, m);
    const u = uninstall(local.app, "vesper");
    expect(u.disabled).toBeNull();
    expect(u.danger).toBe(true);
    // Confirmed, then sent as `{"type":"uninstall","product":"vesper"}`.
    const run = local.app.machine.run(u);
    await vi.waitFor(() => expect(local.app.prompt?.kind).toBe("confirm"));
    expect(local.app.prompt?.title).toBe("Uninstall Vesper?");
    local.app.answer(true);
    expect(await run).toBe(true);
    expect(local.asked.find((a) => a.path === "/server-machine/actions")?.body).toEqual({ type: "uninstall", product: "vesper" });
    local.app.stop();
  });

  it("restarts only services, sends nothing when not confirmed, and is for admins only", async () => {
    const m = machine([product({}), product({ product: "vesper-oriel", name: "Vesper Oriel", state: "installed" })]);
    const { app, asked } = await ready(true, m);
    const restart = (p: string) => app.machine.actions().products.find((x) => x.product === p)!.actions.find((x) => x.action.type === "restart")!;
    expect(restart("vesper-oriel").disabled).toMatch(/isn't a service/);
    const run = app.machine.run(restart("vesper"));
    await vi.waitFor(() => expect(app.prompt).not.toBeNull());
    app.answer(null);
    expect(await run).toBe(false);
    expect(asked.some((a) => a.path === "/server-machine/actions")).toBe(false);
    app.stop();

    const op = await ready(false, m, "operator");
    for (const p of op.app.machine.actions().products) for (const a of p.actions) expect(a.disabled).toMatch(/Only a site admin/);
    op.app.stop();
  });
});
