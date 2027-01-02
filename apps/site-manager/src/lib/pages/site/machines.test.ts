import { describe, expect, it } from "vitest";
import type { LauncherEntry, Phone, SiteDevice, SitePc } from "$protocol";
import { groupFilters, launcherProblem, isServer, machineGroup, machineKind, machineStatus, machines, machinesSummary, ownServer, readyUpdates } from "./machines";

const NOW = Date.parse("2026-12-29T12:00:00Z");
const dev = (over: Partial<SiteDevice>): SiteDevice =>
  ({ fingerprint: "fp", name: "Box", kind: "app", admin: false, health: "online", problems: [], restarting: [], services: [], node: true, ...over }) as SiteDevice;
const pc = (over: Partial<SitePc>): SitePc => ({ id: "p1", name: "Booth PC", role: "operator", apps: [], pairedAt: "2026-12-01T00:00:00Z", ...over }) as unknown as SitePc;
const launcher = (id: string, name: string, over: Record<string, unknown> = {}, entry: Partial<LauncherEntry> = {}): LauncherEntry =>
  ({
    report: { machineId: id, machineName: name, launcherVersion: "0.5.0", platform: "linux-x86_64", roles: [], products: [{ product: "vesper", name: "Vesper", version: "0.5.0", state: "running", restarts: 0 }], health: { cpus: 4, gpus: [] }, ...over },
    lastSeenSeconds: 5,
    online: true,
    pending: [],
    updates: [],
    ...entry,
  }) as unknown as LauncherEntry;

describe("one row per machine", () => {
  it("puts a machine's device, PC and Launcher together by what identifies them", () => {
    const d = dev({ fingerprint: "a", name: "Old name (Vesper)", pc: "p1" });
    const list = machines([d], [pc({})], [launcher("p1", "booth-host")]);
    expect(list).toHaveLength(1);
    expect(list[0]).toMatchObject({ name: "Booth PC", device: d, pc: { id: "p1" }, launcher: { online: true } });
    // A display box, by its display program's fingerprint.
    const box = machines([dev({ fingerprint: "b", name: "Node 7", kind: "output" })], [], [launcher("p2", "Lobby", { mosaicDisplay: { fingerprint: "b" } })]);
    expect(box).toHaveLength(1);
    expect(box[0]!.name).toBe("Lobby");
  });
  it("matches by name only what is there once, never another PC's device nor a browser", () => {
    expect(machines([dev({ name: "booth pc (Vesper)" })], [pc({})], [])).toHaveLength(1);
    expect(machines([dev({ fingerprint: "a", name: "Booth PC" }), dev({ fingerprint: "b", name: "Booth PC" })], [pc({})], [])).toHaveLength(3);
    expect(machines([dev({ name: "Booth PC" })], [pc({}), pc({ id: "p2" })], [])).toHaveLength(3);
    expect(machines([dev({ name: "Booth PC", pc: "p9" })], [pc({})], [])).toHaveLength(2);
    expect(machines([dev({ name: "Booth PC" })], [pc({ browser: true })], [])).toHaveLength(2);
  });
  it("leaves the site's own services and removed devices out, and sorts by name", () => {
    const list = machines([dev({ fingerprint: "a", name: "Zeta" }), dev({ fingerprint: "b", name: "Codex", builtIn: true }), dev({ fingerprint: "c", name: "Gone", health: "removed" })], [pc({ name: "Alpha" })], []);
    expect(list.map((m) => m.name)).toEqual(["Alpha", "Zeta"]);
  });
});

describe("the Vesper servers", () => {
  const box = dev({ fingerprint: "a", name: "Chapel (Vesper)" });
  it("are known by their Launcher or their name in the site", () => {
    expect(isServer(machines([box], [], [])[0]!)).toBe(true);
    expect(isServer(machines([], [], [launcher("p1", "Booth")])[0]!)).toBe(true);
    expect(isServer(machines([], [], [launcher("p1", "Booth", { products: [{ product: "vesper-oriel", name: "Oriel", version: "0.5.0", state: "installed", restarts: 0 }] })])[0]!)).toBe(false);
    expect(isServer(machines([], [pc({})], [])[0]!)).toBe(false);
  });
  it("this app's own one is found by its Node, else by its name", () => {
    const list = machines([box, dev({ fingerprint: "own", name: "booth-host" })], [], [launcher("p1", "Booth", { products: [] })]);
    expect(ownServer(list, { fingerprint: "own", name: "Main server" })?.name).toBe("booth-host");
    const named = machines([box], [], [launcher("p1", "Booth")]);
    expect(ownServer(named, { fingerprint: "own", name: "booth" })?.name).toBe("Booth");
    // Another server's row is never taken for it, nor a computer of its name.
    expect(ownServer(named, { fingerprint: "own", name: "Chapel" })).toBeNull();
    expect(ownServer(machines([], [pc({ name: "Booth" })], []), { fingerprint: null, name: "Booth" })).toBeNull();
    expect(ownServer(named, { fingerprint: null, name: null })).toBeNull();
  });
});

describe("a machine in words", () => {
  const one = (d: SiteDevice[], p: SitePc[], l: LauncherEntry[]) => machines(d, p, l)[0]!;
  it("says what it is", () => {
    expect(machineKind(one([], [pc({ browser: true })], []))).toBe("Web browser");
    expect(machineKind(one([], [], [launcher("p1", "A")]))).toMatch(/^Vesper server · /);
    expect(machineKind(one([], [], [launcher("p1", "A", { products: [], roles: ["display"] })]))).toMatch(/^Display · /);
    expect(machineKind(one([dev({ kind: "output" })], [], []))).toBe("Display");
    expect(machineKind(one([], [pc({})], []))).toBe("Computer");
    // An Android display joins as an input and reports its display service; a camera doesn't.
    const tv = dev({ kind: "input", services: [{ id: "display", name: "IDN Display service", state: "running" }] });
    expect(machineKind(one([tv], [], []))).toBe("Display");
    expect(machineGroup(one([tv], [], []))).toBe("screens");
    expect(machineKind(one([dev({ kind: "input" })], [], []))).toBe("Input");
  });
  it("says how it is: a device out of reach is a fault, a computer that is off isn't", () => {
    expect(machineStatus(one([dev({ health: "offline" })], [], []), NOW).status).toBe("error");
    expect(machineStatus(one([], [pc({})], [launcher("p1", "A", {}, { online: false, lastSeenSeconds: 7200 })]), NOW)).toMatchObject({ status: "off" });
    expect(machineStatus(one([], [], [launcher("p1", "A")]), NOW)).toEqual({ status: "ok", text: "Online" });
    expect(machineStatus(one([], [pc({})], []), NOW).status).toBe("off");
    expect(machineStatus(one([], [pc({ lastSeen: "2026-12-29T11:59:30Z" })], []), NOW).status).toBe("ok");
    expect(machineStatus(one([], [pc({ lastSeen: "2026-12-29T11:00:00Z" })], []), NOW).status).toBe("off");
  });
  it("says what is wrong with its programs, and counts it", () => {
    const bad = launcher("p1", "A", { products: [{ product: "vesper", name: "Vesper", version: "1", state: "failed", restarts: 3 }] });
    expect(launcherProblem(bad)).toBe("Vesper stopped");
    const m = one([dev({ pc: "p1" })], [], [bad]);
    expect(machineStatus(m, NOW)).toEqual({ status: "warn", text: "Needs attention: Vesper stopped" });
    expect(machinesSummary([m], NOW)).toBe("1 device · 1 online · 1 needs attention");
    expect(machinesSummary([], NOW)).toBe("0 devices · 0 online");
  });
  it("needs no attention for what is acknowledged, and still for the rest", () => {
    const at = "2026-12-29T10:00:00Z";
    const off = one([dev({ health: "offline", lastSeen: at })], [], []);
    const open = machineStatus(off, NOW);
    expect(machineStatus(off, NOW, new Set([`offline:fp:${at}`]))).toEqual({ status: "off", text: open.text });
    // (It was there since, and is away again.)
    expect(machineStatus(off, NOW, new Set(["offline:fp:2026-12-28T10:00:00Z"]))).toEqual(open);

    const problem = (name: string, text: string) => ({ key: `${name}:warning`, problem: name, level: "warning" as const, text, fields: {} });
    const ill = one([dev({ pc: "p1", health: "needsAttention", reason: "clock not locked", problems: [problem("clock_unlocked", "clock not locked"), problem("disk_full", "the disk is full")] })], [], [launcher("p1", "A", { products: [{ product: "vesper", name: "Vesper", version: "1", state: "failed", restarts: 3 }] })]);
    const acked = ["problem:fp:clock_unlocked:warning"];
    const text = () => machineStatus(ill, NOW, new Set(acked)).text;
    expect(text()).toBe("Needs attention: the disk is full");
    acked.push("problem:fp:disk_full:warning");
    expect(text()).toBe("Needs attention: Vesper stopped");
    expect(groupFilters([ill, off], null, NOW, new Set(acked)).map((f) => f.dot)).toEqual([undefined, "warn", "error"]);
    acked.push("stopped:p1:vesper");
    expect(machineStatus(ill, NOW, new Set(acked))).toEqual({ status: "ok", text: "Online" });
    expect(machinesSummary([ill], NOW, new Set(acked))).toBe("1 device · 1 online");
  });
  it("offers the updates it can start now", () => {
    const u = [{ product: "vesper", version: "0.6.0", package: "x" }];
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u }))).toEqual([{ product: "vesper", name: "Vesper", version: "0.6.0" }]);
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u, online: false }))).toEqual([]);
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u, pending: [{ type: "update", product: "vesper", version: "0.6.0" }] as LauncherEntry["pending"] }))).toEqual([]);
    expect(readyUpdates(null)).toEqual([]);
  });
});

describe("the filters above the list", () => {
  const server = dev({ fingerprint: "a", name: "Chapel (Vesper)" });
  const screen = dev({ fingerprint: "b", name: "Lobby", kind: "output", health: "offline" });
  const camera = dev({ fingerprint: "c", name: "Camera", kind: "input" });
  it("puts each machine under one of them", () => {
    const list = machines([server, screen, camera], [pc({}), pc({ id: "p2", name: "Office", browser: true })], [launcher("p3", "Booth")]);
    expect(Object.fromEntries(list.map((m) => [m.name, machineGroup(m)]))).toEqual({ Chapel: "servers", Booth: "servers", Lobby: "screens", Camera: "other", "Booth PC": "computers", Office: "computers" });
    // The app's own server is one, whatever its row says.
    expect(machineGroup(list.find((m) => m.name === "Camera")!, true)).toBe("servers");
  });
  it("counts them and marks where something is wrong; one kind alone needs no filter", () => {
    const ill = { ...server, faults: { errors: 0, warnings: 2 } } as SiteDevice;
    const list = machines([ill, screen], [pc({ lastSeen: new Date(NOW).toISOString() })], []);
    expect(groupFilters(list, null, NOW)).toEqual([
      { value: "all", label: "All 3" },
      { value: "servers", label: "Servers 1", dot: "warn", title: "1 needs attention" },
      { value: "computers", label: "Computers 1", dot: undefined, title: undefined },
      { value: "screens", label: "Screens 1", dot: "error", title: "1 needs attention" },
    ]);
    expect(groupFilters(machines([server], [], []), null, NOW)).toEqual([]);
    expect(groupFilters([], null, NOW)).toEqual([]);
  });
  it("has the phones as a kind of their own, never taken for a computer of the same name", () => {
    const phone = { id: "x1", name: "Booth PC", user: "phone:x1", kind: "phone", state: "active", createdMs: 1, onExpiry: "archive", connected: true, mixes: [], packs: [] } as Phone;
    const list = machines([], [pc({ lastSeen: new Date(NOW).toISOString() })], [], [phone]);
    expect(list.map((m) => [m.key, machineGroup(m), machineKind(m), machineStatus(m, NOW).text])).toEqual([
      ["m-p1", "computers", "Computer", "Online"],
      ["p-x1", "phones", "Phone", "Connected"],
    ]);
    expect(groupFilters(list, null, NOW).map((f) => f.label)).toEqual(["All 2", "Computers 1", "Phones & tablets 1"]);
  });
});
