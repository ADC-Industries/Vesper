import { describe, expect, it } from "vitest";
import type { LauncherEntry, SiteDevice, SitePc } from "$protocol";
import { launcherProblem, machineKind, machineStatus, machines, machinesSummary, readyUpdates } from "./machines";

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

describe("a machine in words", () => {
  const one = (d: SiteDevice[], p: SitePc[], l: LauncherEntry[]) => machines(d, p, l)[0]!;
  it("says what it is", () => {
    expect(machineKind(one([], [pc({ browser: true })], []))).toBe("Web browser");
    expect(machineKind(one([], [], [launcher("p1", "A")]))).toMatch(/^Vesper server · /);
    expect(machineKind(one([], [], [launcher("p1", "A", { products: [], roles: ["display"] })]))).toMatch(/^Display · /);
    expect(machineKind(one([dev({ kind: "output" })], [], []))).toBe("Display");
    expect(machineKind(one([], [pc({})], []))).toBe("Computer");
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
  it("offers the updates it can start now", () => {
    const u = [{ product: "vesper", version: "0.6.0", package: "x" }];
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u }))).toEqual([{ product: "vesper", name: "Vesper", version: "0.6.0" }]);
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u, online: false }))).toEqual([]);
    expect(readyUpdates(launcher("p1", "A", {}, { updates: u, pending: [{ type: "update", product: "vesper", version: "0.6.0" }] as LauncherEntry["pending"] }))).toEqual([]);
    expect(readyUpdates(null)).toEqual([]);
  });
});
