import { describe, expect, it } from "vitest";
import type { LauncherEntry, MachineFaults, ProgramRestarts, SiteDevice } from "$protocol";
import { brokenMachines, countsText, covered, deviceProblems, faultCounts, machineCounts, problemMeta, problemsView, restartText } from "./faults";
import { machines } from "./machines";

const dev = (over: Partial<SiteDevice> = {}): SiteDevice =>
  ({ fingerprint: "fp", name: "Chapel Box (Vesper)", kind: "app", health: "online", problems: [], restarting: [], services: [], node: true, ...over }) as SiteDevice;
const problem = (level: "error" | "warning" | "info" | "ok", text: string) => ({ key: `${text}:${level}`, problem: text, level, text, fields: {} });
/** A Launcher whose report says an update of its one program failed. */
const launcher = (id: string): LauncherEntry =>
  ({
    report: { machineId: id, machineName: "Chapel Box", roles: [], products: [{ product: "vesper", name: "Vesper", version: "0.5.0", state: "running", restarts: 0, lastUpdate: { to: "0.6.0", result: "failed", message: "no space left", at: at(9, 0) } }] },
    online: true,
    pending: [],
    updates: [],
  }) as unknown as LauncherEntry;
const updateKey = () => `update:m1:vesper:${at(9, 0)}`;
/** Local times, so the words are the same wherever this runs. */
const at = (h: number, m: number) => new Date(2026, 0, 4, h, m).toISOString();
const clock = (h: number, m: number) => new Date(2026, 0, 4, h, m).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
const NOW = new Date(2026, 0, 4, 11, 0).getTime();

describe("how much is wrong on a machine", () => {
  it("is what its server says, else what the site's list has", () => {
    expect(faultCounts(dev({ faults: { errors: 2, warnings: 1 }, problems: [problem("error", "x")] }))).toEqual({ errors: 2, warnings: 1 });
    expect(faultCounts(dev({ problems: [problem("warning", "a"), problem("info", "b"), problem("error", "c")] }))).toEqual({ errors: 1, warnings: 1 });
  });
  it("is nothing for one that is off, removed or without a device", () => {
    for (const health of ["offline", "removed"] as const) expect(faultCounts(dev({ health, faults: { errors: 1, warnings: 0 } }))).toEqual({ errors: 0, warnings: 0 });
    expect(faultCounts(null)).toEqual({ errors: 0, warnings: 0 });
  });
  it("is said in words", () => {
    expect(countsText({ errors: 1, warnings: 2 })).toBe("1 error, 2 warnings");
    expect(countsText({ errors: 0, warnings: 1 })).toBe("1 warning");
  });
  it("puts a machine with errors on Overview, not one with warnings", () => {
    const list = machines([dev({ fingerprint: "a", faults: { errors: 1, warnings: 1 } }), dev({ fingerprint: "b", name: "Lobby", faults: { errors: 0, warnings: 3 } })], [], []);
    expect(brokenMachines(list)).toEqual([{ key: "d-a", name: "Chapel Box", problems: 2 }]);
  });
  it("leaves out what is acknowledged, and nothing else", () => {
    const d = dev({ problems: [problem("error", "a"), problem("warning", "b")] });
    expect(faultCounts(d, new Set(["problem:fp:a:error"]))).toEqual({ errors: 0, warnings: 1 });
    // Acknowledged as a warning, it is an error now.
    expect(faultCounts(d, new Set(["problem:fp:a:warning"]))).toEqual({ errors: 1, warnings: 1 });
    expect(brokenMachines(machines([d], [], []), new Set(["problem:fp:a:error"]))).toEqual([]);
  });
  it("counts what its Launcher says too", () => {
    const m = { device: dev({ faults: { errors: 1, warnings: 0 } }), launcher: launcher("m1") };
    expect(machineCounts(m)).toEqual({ errors: 1, warnings: 1 });
    expect(machineCounts(m, new Set([updateKey()]))).toEqual({ errors: 1, warnings: 0 });
  });
});

describe("what a line on Overview acknowledges", () => {
  it("is everything open on its machines; a server's own list is read first", () => {
    const server = dev({ fingerprint: "a", faults: { errors: 1, warnings: 0 } });
    const lobby = dev({ fingerprint: "b", name: "Lobby", problems: [problem("error", "x"), problem("warning", "y")] });
    const away = dev({ fingerprint: "c", name: "Side", health: "offline", lastSeen: at(8, 0), faults: { errors: 1, warnings: 0 } });
    expect(covered(machines([server, lobby, away], [], []), new Set(["problem:b:y:warning"]))).toEqual({
      alerts: [
        { key: "problem:b:x:error", text: "x", machine: "Lobby" },
        { key: `offline:c:${at(8, 0)}`, text: "It is offline.", machine: "Side" },
      ],
      servers: [{ fingerprint: "a", name: "Chapel Box" }],
    });
  });
});

describe("the words", () => {
  it("name the program and since when", () => {
    expect(problemMeta({ program: "Sound desk", since: at(10, 42) }, NOW)).toBe(`Sound desk · since Today ${clock(10, 42)}`);
    expect(problemMeta({}, NOW)).toBe("");
  });
  it("say how often a program crashed, and when last", () => {
    const p: ProgramRestarts = { name: "Sound desk", restarts: 5, crashes: 3, windowSecs: 3600, lastCrash: { at: at(10, 42), why: "ended by signal 9 (killed)" } };
    expect(restartText(p)).toBe(`Sound desk: crashed 3 times in the last hour, last at ${clock(10, 42)}`);
    expect(restartText({ ...p, crashes: 1 })).toBe(`Sound desk: crashed once in the last hour, at ${clock(10, 42)}`);
    expect(restartText({ ...p, windowSecs: 600, lastCrash: undefined })).toBe("Sound desk: crashed 3 times in the last 10 minutes");
  });
});

describe("a machine's list", () => {
  const said: MachineFaults = { faults: [{ key: "Sound desk:error:card_gone", program: "Sound desk", level: "error", text: "The sound card is gone.", since: at(10, 0) }], programs: [] };
  const view = (d: SiteDevice | null, server: boolean, s: MachineFaults | null, status?: number, l: LauncherEntry | null = null) =>
    problemsView({ name: "Chapel Box", device: d, launcher: l, server, fingerprint: d?.fingerprint ?? null }, s, status === undefined ? null : { status, text: "no" });
  const keys = (v: ReturnType<typeof view>) => v?.list.map((p) => p.key);
  it("is what the server says, with what only the site knows", () => {
    const v = view(dev({ problems: [problem("error", "The sound card is gone."), problem("warning", "An update failed")] }), true, said);
    // (Told twice: one problem, acknowledged for both.)
    expect(v?.list[0]).toEqual({ key: "fault:fp:Sound desk:error:card_gone", also: ["problem:fp:The sound card is gone.:error"], level: "error", text: "The sound card is gone.", program: "Sound desk", since: at(10, 0) });
    expect(v?.list.slice(1)).toEqual([{ key: "problem:fp:An update failed:warning", level: "warning", text: "An update failed" }]);
    expect(v).toMatchObject({ restarted: [], note: null });
    expect(view(dev(), true, null)).toBeNull();
    // (This server without a device in the site.)
    expect(keys(view(null, true, said))).toEqual(["fault:self:Sound desk:error:card_gone"]);
  });
  it("is what the site knows of any other device, errors first", () => {
    const d = dev({ problems: [problem("info", "c"), problem("warning", "b"), problem("ok", "d"), problem("error", "a")] });
    expect(deviceProblems(d).map((p) => p.text)).toEqual(["a", "b", "c"]);
    expect(view(d, false, null)).toMatchObject({ list: deviceProblems(d), note: null });
    expect(view(d, true, null, 404)).toMatchObject({ list: deviceProblems(d), note: null });
  });
  it("has what its row says of its programs, with why", () => {
    const failed = { key: updateKey(), level: "warning", text: "The update to 0.6.0 failed: no space left", program: "Vesper", since: at(9, 0) };
    expect(view(dev(), true, said, undefined, launcher("m1"))?.list[1]).toEqual(failed);
    // (A computer the site knows by its Launcher alone.)
    expect(view(null, false, null, undefined, launcher("m1"))?.list).toEqual([failed]);
  });
  it("says so when a machine is offline, too old or out of reach", () => {
    const off = view(dev({ health: "offline", lastSeen: at(8, 0) }), true, said);
    expect(off?.note).toBe("Chapel Box is offline, so what is wrong there can't be read.");
    expect(keys(off)).toEqual([`offline:fp:${at(8, 0)}`]);
    expect(view(dev(), true, said, 501)?.note).toContain("runs an older Vesper that can't say what is wrong");
    expect(view(dev(), true, said, 503)?.note).toContain("can't be reached right now");
    expect(view(dev(), true, null, 500)?.note).toBe("Couldn't read what is wrong on Chapel Box: no");
  });
});
