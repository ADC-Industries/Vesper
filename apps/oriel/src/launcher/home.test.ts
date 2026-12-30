// The Launcher's home and Programs table (home.ts): what each app's button says and does.

import { describe, expect, it } from "vitest";
import { home, programs, updateLine, type HomeUi } from "./home";
import type { MachineProduct, MachineView, Overview } from "./types";

const ui = (over: Partial<HomeUi> = {}): HomeUi => ({ inTray: true, openApps: [], busy: {}, ...over });
const prod = (key: string, product: string, over: Partial<MachineProduct> = {}): MachineProduct => ({ key, product, name: key, what: "", wanted: true, default: true, installed: true, available: true, version: "0.5.1", ...over });
const machine = (products: MachineProduct[], role = "both"): MachineView => ({ platform: "windows-x86_64", role, roleChosen: true, roles: [], products });
const report = (product: string, name: string, state = "installed", over: object = {}) => ({ product, name, version: "0.5.1", state, ...over });
const overview = (products: object[], over: object = {}): Overview =>
  ({ status: { machineName: "Booth PC", launcherVersion: "0.5.17", platform: "windows-x86_64", products, health: {} }, available: {}, kinds: {}, channel: {}, programs: { "vesper-oriel": "oriel.exe", "vesper-site-manager": "vesper-site-manager.exe" }, ...over }) as unknown as Overview;

const MACHINE = machine([
  prod("oriel", "vesper-oriel"),
  prod("site-manager", "vesper-site-manager"),
  prod("transept", "vesper-transept", { installed: false, version: undefined }),
  prod("server", "vesper"),
  prod("codex", ""),
]);
const PRODUCTS = [report("vesper-oriel", "Oriel"), report("vesper-site-manager", "Site Manager"), report("vesper", "Vesper", "running"), report("vesper-launcher", "Launcher")];

describe("home", () => {
  it("shows every app with Install, Open or Running, and what runs in the background apart", () => {
    const h = home(overview(PRODUCTS), MACHINE, ui({ openApps: ["vesper-oriel"] }));
    expect(h.apps.map((a) => [a.name, a.button, a.act])).toEqual([
      ["Oriel", "Running", "open"],
      ["Transept", "Install", "install"],
      ["Site Manager", "Open", "open"],
    ]);
    expect(h.background.map((a) => [a.name, a.button])).toEqual([["Vesper server", "Running"]]);
  });

  it("offers nothing to open in a web browser, and says why an app can't be had here", () => {
    const m = machine([prod("oriel", "vesper-oriel"), prod("cantor", "vesper-cantor", { installed: false, available: false, note: "Not for this PC." })]);
    const [oriel, cantor] = home(overview(PRODUCTS), m, ui({ inTray: false, openApps: null })).apps;
    expect(oriel).toMatchObject({ button: "Installed", act: null });
    expect(cantor).toMatchObject({ button: "Install", act: null, problem: "Not for this PC." });
  });

  it("says how an install goes, and offers it again when it failed", () => {
    const at = (p: object) => home(overview(PRODUCTS, { run: { state: "applying", products: [{ key: "transept", name: "Transept", action: "install", ...p }] } }), MACHINE, ui()).apps[1]!;
    expect(at({ phase: "waiting" })).toMatchObject({ button: "Waiting…", act: null, look: "work" });
    expect(at({ phase: "downloading", percent: 46 }).act).toBeNull();
    expect(at({ phase: "failed", message: "No room on the disk." })).toMatchObject({ button: "Try again", act: "install", problem: "No room on the disk." });
  });

  it("an app the server goes without for now has Install, which says why it isn't here", () => {
    const m = (installing: boolean) => ({ key: "transept", product: "vesper-transept", name: "Transept", what: "", note: "It is installed at night.", installing });
    const ov = (installing = false, products: object[] = []) => overview(PRODUCTS, { run: { state: "done", products, missing: [m(installing)] } });
    const at = (o: Overview, u = ui()) => home(o, MACHINE, u).apps[1]!;
    expect(at(ov(false, [{ key: "transept", action: "install", phase: "later" }]))).toMatchObject({ button: "Install", act: "installNow", problem: "", later: "It is installed at night." });
    expect(at(ov(true))).toMatchObject({ button: "Waiting…", act: null, look: "work" });
    expect(at(ov(true, [{ key: "transept", action: "install", phase: "downloading", percent: 31 }]))).toMatchObject({ button: "Downloading 31%", percent: 31 });
    expect(at(ov(), ui({ busy: { "vesper-transept": { tried: true } } }))).toMatchObject({ button: "Try again", act: "installNow", problem: "It couldn't be installed", later: "It is installed at night." });
    expect(programs(ov(), MACHINE, ui(), { add: null }).find((r) => r.key === "transept")).toMatchObject({ change: "installNow", note: "It is installed at night.", bad: false });
  });

  it("a server that stopped by itself can be started again", () => {
    const h = home(overview([report("vesper", "Vesper", "failed")]), MACHINE, ui());
    expect(h.background[0]).toMatchObject({ button: "Restart", act: "start", problem: "Stopped by itself" });
  });

  it("a box behind a TV shows its display alone", () => {
    const h = home(overview([]), machine([prod("oriel", "vesper-oriel", { installed: false }), prod("display", "vesper-mosaic-display")], "display"), ui());
    expect(h.apps).toEqual([]);
    expect(h.background.map((b) => b.key)).toEqual(["display"]);
  });
});

describe("the update line", () => {
  it("names one or two, counts more, and says nothing without any", () => {
    const line = (available: Record<string, string>) => updateLine(overview(PRODUCTS, { available }))?.text ?? null;
    expect(line({})).toBeNull();
    expect(line({ "vesper-oriel": "0.5.2" })).toBe("Update ready: Oriel 0.5.2");
    expect(line({ "vesper-oriel": "0.5.2", vesper: "0.5.3" })).toBe("Update ready: Oriel 0.5.2, Vesper server 0.5.3");
    expect(line({ "vesper-oriel": "0.5.2", vesper: "0.5.3", "vesper-site-manager": "0.1.2" })).toBe("3 updates are ready");
    // (Not one already being installed.)
    expect(updateLine(overview([report("vesper-oriel", "Oriel", "updating")], { available: { "vesper-oriel": "0.5.2" } }))).toBeNull();
  });
});

describe("the Programs table", () => {
  const rows = (ov: Overview, over: Partial<HomeUi> = {}) => new Map(programs(ov, MACHINE, ui(over), { add: [{ product: "vesper-transept", stable: "0.1.11" }] }).map((r) => [r.key, r]));

  it("has the version here, the newest, and what can be done; the Launcher last", () => {
    const r = rows(overview(PRODUCTS, { available: { "vesper-oriel": "0.5.2" } }));
    expect([...r.keys()].at(-1)).toBe("vesper-launcher");
    expect(r.get("oriel")).toMatchObject({ current: "0.5.1", newest: "0.5.2", change: "uninstall" });
    expect(r.get("transept")).toMatchObject({ installed: false, current: "", newest: "0.1.11", change: "install", open: null });
    expect(r.get("vesper-launcher")).toMatchObject({ change: null, open: null });
  });

  it("says an update that failed changed nothing, until it is dismissed", () => {
    const ov = overview([report("vesper-oriel", "Oriel", "installed", { lastUpdate: { result: "rolledBack", message: "It didn't start." } })]);
    expect(rows(ov).get("oriel")).toMatchObject({ bad: true, note: "The update didn't work, so nothing changed: It didn't start." });
    expect(rows(ov, { busy: { "vesper-oriel": { dismissed: true } } }).get("oriel")).toMatchObject({ bad: false, note: "" });
  });

  it("waits while something happens to a program", () => {
    expect(rows(overview([report("vesper-oriel", "Oriel", "updating")])).get("oriel")!.busy).toBe("Updating…");
  });
});
