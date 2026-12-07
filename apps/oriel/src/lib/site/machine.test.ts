// The shared machine state on the server pass-through (the admin panel's Server machine page):
// the newer versions from the site's update channel, what can be added, and the actions the
// page has. (The same state on the Launcher's own API: src/launcher/state.test.ts.)

import { afterEach, describe, expect, it, vi } from "vitest";
import type { LauncherEntry, LauncherProduct, ServerMachineStatus } from "$protocol";
import { RestClient } from "@vesper/client";
import { MachineState, serverMachineSource } from "./machine.svelte";

const BASE = "http://192.0.2.10:5555";
const product = (over: Partial<LauncherProduct>): LauncherProduct => ({ product: "vesper", name: "Vesper", version: "0.5.0", state: "running", restarts: 0, ...over });
const status: ServerMachineStatus = {
  reachable: true,
  launcher: { machineId: "m-1", machineName: "booth-server", launcherVersion: "0.5.0", platform: "linux-x86_64", roles: [], products: [product({}), product({ product: "vesper-oriel", name: "Vesper Oriel", state: "installed" })], health: { cpus: 8, gpus: [] } },
};
const entry = { report: { machineId: "m-1" }, updates: [{ product: "vesper-oriel", version: "0.5.1" }], pending: [] } as unknown as LauncherEntry;

function server(opts: { forbidden?: boolean } = {}) {
  const asked: { method: string; path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const u = new URL(url);
    const path = u.pathname.replace(/^\/api\/v1/, "");
    const method = init?.method ?? "GET";
    asked.push({ method, path, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    const json = (s: number, v: unknown) => Promise.resolve(new Response(JSON.stringify(v), { status: s }));
    if (opts.forbidden) return json(403, { error: { code: "forbidden", message: "admins only" } });
    if (path === "/server-machine") return json(200, status);
    if (path === "/updates/launchers") return json(200, [entry]);
    if (path === "/updates/catalogue") return json(200, { products: [{ product: "vesper-mosaic-display", name: "Mosaic Display", stable: "0.5.0", platforms: [], sources: ["channel"] }] });
    if (path === "/server-machine/actions") return json(409, { error: { code: "conflict", message: "not installed" } });
    return json(404, { error: { code: "notFound", message: "no" } });
  });
  return asked;
}

const host = { confirm: async () => true, notice: () => {} };
const src = (local: boolean, admin = true) =>
  serverMachineSource({ rest: () => new RestClient({ baseUrl: BASE, token: () => null }), has: (c) => c === "updates", local: () => local, admin: () => admin });

describe("the server machine through the site's server", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reads the machine, its updates from the site's channel and what can be added", async () => {
    const asked = server();
    const m = new MachineState(src(false), host);
    await m.load();
    expect(m.status?.launcher?.machineName).toBe("booth-server");
    expect(m.updates).toEqual({ "vesper-oriel": "0.5.1" });
    expect(m.catalogue.map((c) => c.product)).toEqual(["vesper-mosaic-display"]);
    expect(asked.find((a) => a.path === "/updates/catalogue")).toBeTruthy();
    const a = m.actions();
    expect(a.products.find((p) => p.product === "vesper-oriel")!.actions.map((x) => x.label)).toEqual(["Restart", "Update to 0.5.1", "Uninstall"]);
    // Elsewhere than the server machine: the server's uninstall is off.
    expect(a.products.find((p) => p.product === "vesper")!.actions.find((x) => x.action.type === "uninstall")!.disabled).toMatch(/Only on the server machine/);
  });

  it("says a non-admin can't see it", async () => {
    server({ forbidden: true });
    const m = new MachineState(src(false, false), host);
    await m.load();
    expect(m.problem).toMatch(/Only a site admin sees the server machine/);
  });

  it("sends an action and says the server's refusal in words; has no Start or Stop", async () => {
    const asked = server();
    const m = new MachineState(src(true), host);
    await expect(m.send({ type: "uninstall", product: "vesper-mosaic-display" })).rejects.toThrow("not installed");
    expect(asked.find((a) => a.path === "/server-machine/actions")?.body).toEqual({ type: "uninstall", product: "vesper-mosaic-display" });
    await expect(m.send({ type: "start", product: "vesper" })).rejects.toThrow(/no start/);
    expect(m.busy).toBeNull();
  });
});
