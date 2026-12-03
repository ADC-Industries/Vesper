// The web admin panel: how it starts (the server machine itself is admin without pairing; any
// other browser pairs), its pages and addresses, and the server machine's actions.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LauncherProduct, ServerInfo, ServerMachineStatus, SiteSession, SiteStatus } from "$protocol";
import { creds } from "../../lib/connection/creds";
import type { KVStore } from "../../lib/connection/storage";
import { AdminState } from "../admin.svelte";
import { NAV, pageFromPath, pathOf, startPage, visibleNav } from "../nav";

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

describe("the admin panel starts", () => {
  let saved: unknown;
  let admin: AdminState | null = null;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
  });
  afterEach(() => {
    admin?.stop();
    admin = null;
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  it("as the site's admin without pairing in a browser on the server machine", async () => {
    const asked = server({ local: true });
    admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin/pcs");
    expect(admin.phase).toBe("ready");
    expect(admin.local).toBe(true);
    expect(admin.link.pairing).toBeNull();
    expect(admin.page).toBe("pcs");
    // Never a pairing request, and no key sent.
    expect(asked.some((a) => a.path === "/pair")).toBe(false);
    expect(asked.every((a) => a.auth === null)).toBe(true);
    expect(admin.siteKey()).toBeNull();
  });

  it("pairs a browser elsewhere with the server's code, then uses its key", async () => {
    const asked = server();
    admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin");
    expect(admin.phase).toBe("pair");
    expect(admin.local).toBe(false);
    await admin.pair("604 217".replace(/\s/g, ""));
    expect(admin.phase).toBe("ready");
    expect(admin.local).toBe(false);
    const pair = asked.find((a) => a.path === "/pair");
    expect(pair?.body).toMatchObject({ code: "604217", browser: true });
    // From now on requests carry the browser's key; the next start uses it without pairing.
    await admin.site.loadStatus();
    expect(asked.at(-1)?.auth).toBe(`Bearer ${KEY}`);
    admin.stop();
    const again = new AdminState(ORIGIN, 60_000);
    await again.boot("/admin");
    expect(again.phase).toBe("ready");
    again.stop();
  });

  it("stays on the pairing page after a wrong code, saying so", async () => {
    server();
    admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin");
    await admin.pair("111111");
    expect(admin.phase).toBe("pair");
    expect(admin.link.connectError).toMatch(/code is not right/);
  });

  it("opens Setup while the site isn't set up, unless a page was asked for", async () => {
    server({ local: true, site: status({ setup: { setUp: false, youHold: true } }) });
    admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin");
    await vi.waitFor(() => expect(admin?.page).toBe("setup"));
  });

  it("says when the server can't be reached", async () => {
    vi.stubGlobal("fetch", () => Promise.reject(new TypeError("unreachable")));
    admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin");
    expect(admin.phase).toBe("unreachable");
    expect(admin.link.connectError).toMatch(/Could not reach/);
  });
});

describe("the admin panel's pages", () => {
  it("are in two groups, each at /admin/<page>", () => {
    expect(NAV.map((g) => g.name)).toEqual(["Site administration", "Maintenance & status"]);
    expect(NAV[0]!.items.map((i) => i.id)).toEqual(["setup", "security", "pcs", "codes", "users", "codex", "updates"]);
    expect(NAV[1]!.items.map((i) => i.id)).toEqual(["machine", "outputs", "status", "machines", "logs"]);
    for (const g of NAV) for (const i of g.items) expect(pageFromPath(pathOf(i.id))).toBe(i.id);
    expect(pageFromPath("/admin")).toBeNull();
    expect(pageFromPath("/admin/")).toBeNull();
    expect(pageFromPath("/admin/nope")).toBeNull();
    expect(pageFromPath("/admin/pcs/extra")).toBe("pcs");
  });

  it("list Setup only while the site isn't set up, and pages only with their capability", () => {
    const ids = (v: ReturnType<typeof visibleNav>) => v.flatMap((g) => g.items.map((i) => i.id));
    expect(ids(visibleNav("none", () => true))).not.toContain("setup");
    expect(ids(visibleNav("wizard", () => true))).toContain("setup");
    expect(ids(visibleNav("held", () => true))).toContain("setup");
    const noCodex = ids(visibleNav("none", (c) => c !== "codex" && c !== "updates"));
    expect(noCodex).not.toContain("codex");
    expect(noCodex).not.toContain("updates");
    expect(noCodex).toContain("machine");
  });

  it("start on the page asked for, else Setup while not set up, else Security", () => {
    expect(startPage("logs", "wizard")).toBe("logs");
    expect(startPage(null, "wizard")).toBe("setup");
    expect(startPage(null, "held")).toBe("setup");
    expect(startPage(null, "none")).toBe("security");
    expect(startPage("setup", "none")).toBe("security");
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
    const admin = new AdminState(ORIGIN, 60_000);
    await admin.boot("/admin/machine");
    if (!local) await admin.pair("604217");
    await admin.site.loadStatus();
    await admin.machine.load();
    return { admin, asked };
  }

  it("offers Uninstall of the Vesper server only in a browser on the server machine", async () => {
    const m = machine([product({}), product({ product: "vesper-oriel", name: "Vesper Oriel", state: "installed" })]);
    const remote = await ready(false, m);
    const uninstall = (a: AdminState, p: string) => a.machine.actions().products.find((x) => x.product === p)!.actions.find((x) => x.action.type === "uninstall")!;
    expect(uninstall(remote.admin, "vesper").disabled).toMatch(/Only on the server machine/);
    expect(uninstall(remote.admin, "vesper-oriel").disabled).toBeNull();
    // Refused without asking anything of the server.
    expect(await remote.admin.machine.run(uninstall(remote.admin, "vesper"))).toBe(false);
    expect(remote.asked.some((a) => a.path === "/server-machine/actions")).toBe(false);
    remote.admin.stop();

    // (A browser on the server machine that never paired.)
    (creds as unknown as { kv: unknown }).kv = memStore();
    const local = await ready(true, m);
    const u = uninstall(local.admin, "vesper");
    expect(u.disabled).toBeNull();
    expect(u.danger).toBe(true);
    // Confirmed, then sent as `{"type":"uninstall","product":"vesper"}`.
    const run = local.admin.machine.run(u);
    await vi.waitFor(() => expect(local.admin.prompt?.kind).toBe("confirm"));
    expect(local.admin.prompt?.title).toBe("Uninstall Vesper?");
    local.admin.answer(true);
    expect(await run).toBe(true);
    expect(local.asked.find((a) => a.path === "/server-machine/actions")?.body).toEqual({ type: "uninstall", product: "vesper" });
    local.admin.stop();
  });

  it("restarts only services, sends nothing when not confirmed, and is for admins only", async () => {
    const m = machine([product({}), product({ product: "vesper-oriel", name: "Vesper Oriel", state: "installed" })]);
    const { admin, asked } = await ready(true, m);
    const restart = (p: string) => admin.machine.actions().products.find((x) => x.product === p)!.actions.find((x) => x.action.type === "restart")!;
    expect(restart("vesper-oriel").disabled).toMatch(/isn't a service/);
    const run = admin.machine.run(restart("vesper"));
    await vi.waitFor(() => expect(admin.prompt).not.toBeNull());
    admin.answer(null);
    expect(await run).toBe(false);
    expect(asked.some((a) => a.path === "/server-machine/actions")).toBe(false);
    admin.stop();

    const op = await ready(false, m, "operator");
    for (const p of op.admin.machine.actions().products) for (const a of p.actions) expect(a.disabled).toMatch(/Only a site admin/);
    op.admin.stop();
  });
});
