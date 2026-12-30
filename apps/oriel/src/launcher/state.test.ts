// The Launcher window's state on a stand-in for the Launcher's local API (synthetic data): the
// products through the shared machine state, the setup's choice, the card's actions, and the
// admin password's reset.

import { describe, expect, it } from "vitest";
import type { LauncherProduct } from "$protocol";
import { LauncherApi, type Fetch } from "./api";
import * as L from "./logic";
import { launcherMachineSource } from "./machineSource";
import { LauncherState } from "./state.svelte";
import type { MachineView, Overview } from "./types";
import { footerFor } from "./wizard";

const product = (over: Partial<LauncherProduct>): LauncherProduct => ({ product: "vesper", name: "Vesper server", version: "0.5.0", state: "running", restarts: 0, ...over });

function overview(over: Partial<Overview> = {}): Overview {
  return {
    status: {
      machineId: "m-1",
      machineName: "BOOTH-PC",
      launcherVersion: "0.5.0",
      platform: "linux-x86_64",
      products: [product({}), product({ product: "vesper-oriel", name: "Oriel", state: "installed" }), product({ product: "vesper-launcher", name: "Vesper Launcher" })],
      health: { cpus: 8, gpus: [] },
    },
    available: { "vesper-oriel": "0.5.1" },
    kinds: { "vesper-oriel": "package", vesper: "deb", "vesper-launcher": "self" },
    channel: { server: null, problem: null },
    setup: { firstRun: false, join: { state: "joined", server: "http://192.0.2.10:5555", serverName: "Example Church" }, machineName: "BOOTH-PC", defaultMachineName: "BOOTH-PC", machineId: "m-1" },
    run: { state: "done", products: [] },
    ...over,
  };
}

const ROLES = [
  { id: "both", name: "Both on this PC", available: true, products: ["oriel", "server"] },
  { id: "operator", name: "Operator station", available: true, products: ["oriel"] },
  { id: "server", name: "Server", available: true, products: ["server"] },
  { id: "display", name: "Display box", available: true, products: ["display"] },
];
function machine(over: Partial<MachineView> = {}): MachineView {
  return {
    platform: "linux-x86_64",
    role: "both",
    roleChosen: true,
    roles: ROLES,
    products: [
      { key: "oriel", product: "vesper-oriel", name: "Oriel", what: "The control app", wanted: true, default: true, installed: true, available: true },
      { key: "server", product: "vesper", name: "Vesper server", what: "Sends slides", wanted: true, default: true, installed: true, available: true },
      { key: "codex", name: "Codex", what: "The library", wanted: true, default: true, installed: true, available: true },
      { key: "display", product: "vesper-mosaic-display", name: "Mosaic Display", what: "Shows screens", wanted: false, default: false, installed: false, available: true },
    ],
    site: { mode: "new", name: "Example Church" },
    source: "auto",
    ...over,
  };
}

interface Asked {
  method: string;
  path: string;
  body: unknown;
}

/** A stand-in Launcher: `routes` answer `METHOD /path` (without `/launcher/v1`); records the calls. */
function launcher(routes: Record<string, (body: unknown) => [number, unknown]>, down = false) {
  const asked: Asked[] = [];
  const fetcher: Fetch = async (url, init) => {
    if (down) throw new TypeError("connection refused");
    const path = url.replace(/^\/launcher\/v1/, "");
    const method = init?.method ?? "GET";
    const body = typeof init?.body === "string" && init.body ? JSON.parse(init.body) : undefined;
    asked.push({ method, path, body });
    const h = routes[`${method} ${path.split("?")[0]}`];
    const [status, data] = h ? h(body) : [404, { error: { code: "notFound", message: "no such route" } }];
    return new Response(status === 204 || data === undefined ? null : typeof data === "string" ? data : JSON.stringify(data), { status });
  };
  return { asked, api: new LauncherApi("", fetcher) };
}

describe("this PC's products through the shared machine state", () => {
  it("reads the overview as the machine's report, its updates and the overview itself", async () => {
    const { api } = launcher({ "GET /overview": () => [200, overview()] });
    let seen: Overview | null = null;
    const src = launcherMachineSource(api, (ov) => (seen = ov));
    const s = await src.snapshot();
    expect(s.reachable).toBe(true);
    expect(s.launcher?.machineName).toBe("BOOTH-PC");
    expect(s.launcher?.products.map((p) => p.product)).toEqual(["vesper", "vesper-oriel", "vesper-launcher"]);
    expect(s.updates).toEqual({ "vesper-oriel": "0.5.1" });
    expect(seen!.setup.machineName).toBe("BOOTH-PC");
    // On the machine itself: no admin needed, the server's uninstall offered.
    expect(src.local()).toBe(true);
    expect(src.admin()).toBe(true);
  });

  it("says when the Launcher doesn't answer", async () => {
    const { api } = launcher({}, true);
    let seen: Overview | null | undefined;
    const s = await launcherMachineSource(api, (ov) => (seen = ov)).snapshot();
    expect(s.reachable).toBe(false);
    expect(seen).toBeNull();
  });

  it("sends each action to its route", async () => {
    const outcome = { from: "0.5.0", to: "0.5.1", result: "installed", message: "", at: "2026-12-01T10:00:00Z" };
    const { api, asked } = launcher({
      "POST /products/vesper/start": () => [204, undefined],
      "POST /products/vesper/stop": () => [204, undefined],
      "POST /products/vesper-oriel/uninstall": () => [202, {}],
      "POST /actions": () => [200, outcome],
    });
    const src = launcherMachineSource(api);
    await src.act({ type: "restart", product: "vesper" });
    await src.act({ type: "uninstall", product: "vesper-oriel" });
    expect(await src.act({ type: "update", product: "vesper-oriel", version: "0.5.1" })).toEqual(outcome);
    await src.act({ type: "rollback", product: "vesper-oriel" });
    await src.act({ type: "install", product: "vesper-mosaic-display", version: "0.5.0" });
    expect(asked.map((a) => `${a.method} ${a.path}`)).toEqual([
      "POST /products/vesper/stop",
      "POST /products/vesper/start",
      "POST /products/vesper-oriel/uninstall",
      "POST /actions",
      "POST /actions",
      "POST /actions",
    ]);
    expect(asked.slice(3).map((a) => a.body)).toEqual([
      { type: "update", product: "vesper-oriel", version: "0.5.1" },
      { type: "rollback", product: "vesper-oriel" },
      { type: "install", product: "vesper-mosaic-display", version: "0.5.0" },
    ]);
  });

  it("offers the same actions as Vesper Site Manager, the server's uninstall included (this machine)", async () => {
    const { api } = launcher({ "GET /overview": () => [200, overview()], "GET /catalogue": () => [200, { products: [{ product: "vesper-mosaic-display", name: "Mosaic Display", stable: "0.5.0", platforms: [], sources: ["github"] }] }] });
    const st = new LauncherState(api);
    await st.products.load();
    const a = st.products.actions();
    const of = (p: string) => a.products.find((x) => x.product === p)!.actions.map((x) => [x.action.type, x.disabled]);
    expect(of("vesper")).toEqual([
      ["restart", null],
      ["uninstall", null],
    ]);
    expect(of("vesper-oriel")).toEqual([
      ["restart", "Oriel isn't a service the Launcher runs."],
      ["update", null],
      ["uninstall", null],
    ]);
    expect(a.installs.map((x) => x.label)).toEqual(["Install Mosaic Display 0.5.0"]);
    expect(st.ov?.setup.machineName).toBe("BOOTH-PC");
  });
});

describe("the window", () => {
  it("updates a product to the newer version from its card, and says how it went", async () => {
    const { api, asked } = launcher({
      "GET /overview": () => [200, overview()],
      "POST /actions": () => [200, { from: "0.5.0", to: "0.5.1", result: "installed", message: "", at: "x" }],
    });
    const st = new LauncherState(api);
    await st.refresh();
    await st.updateOrRollback("vesper-oriel", "update-now");
    expect(asked.find((a) => a.path === "/actions")?.body).toEqual({ type: "update", product: "vesper-oriel", version: "0.5.1" });
    expect(st.toast).toBe("Oriel is on version 0.5.1.");
    expect(st.cardUi["vesper-oriel"]).toEqual({});
    st.stop();
  });

  it("installs an app the server goes without now, asking first while a service is on", async () => {
    const app = { key: "oriel", product: "vesper-oriel", name: "Oriel", what: "The control app", note: "Oriel isn't installed yet: it is downloaded.", installing: false };
    let on = true;
    const run = { state: "done", products: [], missing: [{ ...app, installing: true }] };
    const { api, asked } = launcher({
      "GET /overview": () => [200, overview({ run: { state: "done", products: [], missing: [app] } })],
      "POST /products/vesper-oriel/install-now": (b) =>
        on && !(b as { confirm: boolean }).confirm ? [409, { error: { code: "confirm", message: "a service is on" } }] : [202, run],
    });
    const st = new LauncherState(api);
    await st.refresh();
    await st.installNow("vesper-oriel");
    expect(st.cardUi["vesper-oriel"]).toEqual({ asking: true });
    await st.installNow("vesper-oriel", true);
    expect(st.ov?.run?.missing?.[0]?.installing).toBe(true);
    expect(st.cardUi["vesper-oriel"]).toEqual({ tried: true });
    on = false;
    await st.installNow("vesper-oriel");
    expect(asked.filter((a) => a.method === "POST").map((a) => a.body)).toEqual([{ confirm: false }, { confirm: true }, { confirm: false }]);
  });

  it("starts and stops through the machine state, showing it busy meanwhile", async () => {
    const { api, asked } = launcher({ "GET /overview": () => [200, overview()], "POST /products/vesper/stop": () => [204, undefined] });
    const st = new LauncherState(api);
    await st.refresh();
    const p = st.startStop("vesper", "stop");
    expect(st.cardUi.vesper?.busy).toBe("Stopping…");
    await p;
    expect(st.cardUi.vesper?.busy).toBeUndefined();
    expect(asked.some((a) => a.method === "POST" && a.path === "/products/vesper/stop")).toBe(true);
  });

  it("opens the first-run setup by itself, never on a PC an earlier Launcher set up", async () => {
    const { api } = launcher({
      "GET /overview": () => [200, overview({ setup: { ...overview().setup, firstRun: true } })],
      "GET /machine": () => [200, machine({ role: null, roleChosen: false })],
      "GET /sites": () => [200, []],
    });
    const st = new LauncherState(api);
    await st.refresh();
    expect(st.view).toBe("setup");
    expect(st.wz?.step).toBe("role");

    const legacy = launcher({
      "GET /overview": () => [200, overview({ setup: { ...overview().setup, firstRun: true } })],
      "GET /machine": () => [200, machine({ role: "both", roleChosen: false })],
    });
    const st2 = new LauncherState(legacy.api);
    await st2.refresh();
    expect(st2.view).toBe("main");
  });

  it("starts a new site: its name, the library here, and the footer follows", async () => {
    const { api, asked } = launcher({
      "GET /overview": () => [200, overview({ setup: { ...overview().setup, firstRun: true, join: { state: "notJoined" } } })],
      "GET /machine": () => [200, machine({ role: null, roleChosen: false })],
      "GET /sites": () => [200, []],
      "PUT /machine": () => [200, machine()],
    });
    const st = new LauncherState(api);
    await st.refresh();
    await st.lookForSites();
    // No server found: On this PC suggested; someone runs services here: Both.
    expect(st.answers()).toEqual({ conn: "local", operated: true });
    expect(st.roleNow()).toBe("both");
    st.next();
    expect(st.wz?.step).toBe("server");
    expect(footerFor(st)).toMatchObject({ off: true, note: "Give the site a name" });
    st.wz!.siteName = "Example Church";
    expect(footerFor(st)).toMatchObject({ off: false, note: "Next: install" });
    expect(st.choice()).toEqual({ role: "both", products: {}, site: { mode: "new", name: "Example Church", library: "here" } });
    st.next();
    await st.apply();
    expect(asked.find((a) => a.method === "PUT" && a.path === "/machine")?.body).toEqual({ role: "both", products: {}, site: { mode: "new", name: "Example Church", library: "here" } });
    expect(st.wz?.putAt).toBeGreaterThan(0);
  });

  it("shows the Launcher's refusal to remove the server without its words", async () => {
    const { api } = launcher({
      "GET /overview": () => [200, overview()],
      "GET /machine": () => [200, machine()],
      "PUT /machine": () => [409, { error: { code: "confirm", message: 'this removes the Vesper server from this PC: Screens go dark. Send it again with "confirm": true' } }],
    });
    const st = new LauncherState(api);
    await st.refresh();
    await st.loadMachine();
    st.manage("server", false);
    expect(st.wz?.over).toEqual({ server: false });
    await st.apply();
    expect(st.wz?.error).toBe("this removes the Vesper server from this PC: Screens go dark.");
  });
});

describe("the admin password's reset (This PC, on the server machine)", () => {
  it("is offered only where the Vesper server runs", () => {
    expect(L.serverHere(overview())).toBe(true);
    const noServer = overview();
    noServer.status.products = noServer.status.products.filter((p) => p.product !== "vesper");
    expect(L.serverHere(noServer)).toBe(false);
    expect(L.serverHere(noServer, machine())).toBe(true);
  });

  it("asks twice and sends nothing until the two match and are long enough", async () => {
    const { api, asked } = launcher({ "POST /admin-password/reset": () => [204, undefined] });
    const st = new LauncherState(api);
    st.reset.password = "short";
    st.reset.again = "short";
    expect(await st.resetAdminPassword()).toBe(false);
    expect(st.reset.error).toBe("At least 8 characters.");
    st.reset.password = "correct horse battery";
    st.reset.again = "correct horse batery";
    expect(await st.resetAdminPassword()).toBe(false);
    expect(st.reset.error).toBe("The two passwords aren't the same.");
    expect(asked).toEqual([]);
    st.reset.again = "correct horse battery";
    expect(await st.resetAdminPassword()).toBe(true);
    expect(asked).toEqual([{ method: "POST", path: "/admin-password/reset", body: { password: "correct horse battery" } }]);
    // The fields are emptied; it says so.
    expect(st.reset).toMatchObject({ password: "", again: "", done: true, error: "" });
    expect(st.toast).toBe("The admin password was reset.");
    st.stop();
  });

  it("shows why the Launcher couldn't (the server on this PC doesn't answer)", async () => {
    const { api } = launcher({
      "POST /admin-password/reset": () => [503, { error: { code: "unavailable", message: "the Vesper server on this PC doesn't answer: is it running?" } }],
    });
    const st = new LauncherState(api);
    st.reset.password = st.reset.again = "correct horse battery";
    expect(await st.resetAdminPassword()).toBe(false);
    expect(st.reset.error).toBe("the Vesper server on this PC doesn't answer: is it running?");
    expect(st.reset.done).toBe(false);
  });
});

describe("setting a new PC up from a backup", () => {
  const info = { file: "b.vcodex", serverName: "Booth Server", serverId: "id-1", createdAt: "2026-12-20T02:00:00Z", collections: ["Main"] };
  const setup = (answer: () => [number, unknown]) => {
    const l = launcher({ "POST /restore": answer, "PUT /machine": () => [200, machine()] });
    const st = new LauncherState(l.api);
    st.ov = overview();
    st.machine = machine({ role: null, roleChosen: false } as Partial<MachineView>);
    st.openSetup("server", false);
    Object.assign(st.wz!, { role: "both" });
    st.pickSiteMode("restore");
    st.pickBackupFrom("file");
    return { ...l, st };
  };

  it("goes on only once the backup opened, and installs with the restore", async () => {
    const { st, asked } = setup(() => [200, info]);
    expect(footerFor(st).off).toBe(true);
    st.setBackup({ backup: new File(["sealed"], "b.vcodex"), backupPass: "pässphrase" });
    expect(footerFor(st).off).toBe(true);
    await st.checkBackup();
    expect(st.wz!.backupInfo).toEqual(info);
    expect(footerFor(st).off).toBe(false);
    expect(st.choice().site).toEqual({ mode: "restore", library: "here" });
    expect(asked.map((a) => a.path)).toContain("/restore?file=b.vcodex");
    // Another passphrase typed: what was found no longer counts.
    st.setBackup({ backupPass: "another" });
    expect(footerFor(st).off).toBe(true);
    st.stop();
  });

  it("says why a backup didn't open", async () => {
    const { st } = setup(() => [400, { error: { code: "badRequest", message: "The backup didn't open. Check the passphrase, and that the whole file was copied." } }]);
    st.setBackup({ backup: new File(["x"], "b.vcodex"), backupPass: "wrong" });
    await st.checkBackup();
    expect(st.wz!.backupError).toContain("Check the passphrase");
    expect(footerFor(st).off).toBe(true);
    st.stop();
  });

  const cloud = (answer: () => [number, unknown]) => {
    const l = launcher({ "POST /restore/cloud": answer, "PUT /machine": () => [200, machine()] });
    const st = new LauncherState(l.api);
    st.ov = overview();
    st.machine = machine({ role: null, roleChosen: false } as Partial<MachineView>);
    st.openSetup("server", false);
    Object.assign(st.wz!, { role: "both" });
    st.pickSiteMode("restore");
    return { ...l, st };
  };

  it("takes the recovery file, and asks which storage when it holds several", async () => {
    const { st, asked } = cloud(() => [200, { locations: ["Church Drive", "Hall NAS"] }]);
    expect(st.wz!.backupFrom).toBe("cloud");
    expect(footerFor(st)).toMatchObject({ off: true, note: "Say where the backups are" });
    st.setCloud({ file: new File([new Uint8Array([1, 2, 255])], "storage.idnrecovery"), filePass: "a passphrase" });
    await st.checkCloud();
    expect((asked.at(-1)!.body as Record<string, any>)).toEqual({ place: { recovery: "AQL/", recoveryPassphrase: "a passphrase" }, passphrase: "" });
    expect(footerFor(st)).toMatchObject({ off: true, note: "Choose the storage" });
    st.setCloud({ location: "Hall NAS" });
    await st.checkCloud();
    expect((asked.at(-1)!.body as Record<string, any>).place.location).toBe("Hall NAS");
    expect(footerFor(st).off).toBe(false);
    expect(st.choice().site).toEqual({ mode: "restore", library: "here" });
    // Another passphrase: opened again first.
    st.setCloud({ filePass: "another" });
    expect(footerFor(st).off).toBe(true);
    st.stop();
  });

  it("signs in to Google Drive once the install asks for it", async () => {
    const { st, asked } = cloud(() => [200, { locations: [] }]);
    st.setCloud({ by: "drive" });
    await st.checkCloud();
    expect(asked.some((a) => a.path === "/restore/cloud")).toBe(false);
    st.setCloud({ pass: "a passphrase" });
    await st.checkCloud();
    expect(asked.at(-1)!.body).toEqual({ place: { drive: true }, passphrase: "a passphrase" });
    expect(footerFor(st).off).toBe(false);
    // The address pasted back is handed over only when it is one.
    st.wz!.googlePasted = "https://accounts.google.com/o/oauth2/auth";
    await st.finishGoogle();
    expect(asked.some((a) => a.path === "/restore/google")).toBe(false);
    st.wz!.googlePasted = " http://127.0.0.1:53682/?state=abc&code=xyz ";
    await st.finishGoogle();
    expect(asked.at(-1)).toMatchObject({ path: "/restore/google", body: { url: "http://127.0.0.1:53682/?state=abc&code=xyz" } });
    st.stop();
  });

  it("takes a storage's own sign-in without a recovery file", async () => {
    const { st, asked } = cloud(() => [200, { locations: [] }]);
    st.setCloud({ by: "s3", endpoint: " https://s3.example.com ", bucket: "backups", accessKey: "key", secretKey: "secret" });
    await st.checkCloud();
    expect(asked.some((a) => a.path === "/restore/cloud")).toBe(false);
    st.setCloud({ pass: "a passphrase" });
    await st.checkCloud();
    expect((asked.at(-1)!.body as Record<string, any>)).toMatchObject({
      place: { remote: { kind: "s3", endpoint: "https://s3.example.com", bucket: "backups", accessKey: "key", secretKey: "secret" } },
      passphrase: "a passphrase",
    });
    expect(footerFor(st).off).toBe(false);
    st.setCloud({ sitePass: "the site's" });
    await st.checkCloud();
    expect(asked.at(-1)!.body).toMatchObject({ passphrase: "a passphrase", sitePassphrase: "the site's" });
    st.stop();
  });
});
