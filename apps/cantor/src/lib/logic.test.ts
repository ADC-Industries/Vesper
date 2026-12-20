import { describe, expect, it } from "vitest";
import { adminPage, behindLine, connectionBadge, deskInfo, deskLine, effectiveRole, engineLine, mainState, newerState, pageFromHash, rateText, sectionFromHash, snapshotLabel, windowTitle } from "./logic";

const on = { enabled: true, running: true };
const caps = ["ws", "site", "cantor"];

describe("the main view", () => {
  it("is off for operators and admins alike, and only an admin may turn it on", () => {
    const off = { enabled: false, running: false };
    expect(mainState({ capabilities: caps, status: off, role: "admin", access: "open" })).toEqual({ kind: "off", canTurnOn: true });
    expect(mainState({ capabilities: caps, status: off, role: "operator", access: "operatorPcs" })).toEqual({ kind: "off", canTurnOn: false });
  });

  it("refuses a viewer, offering a sign-in where the site has users", () => {
    expect(mainState({ capabilities: caps, status: on, role: "viewer", access: "users" })).toEqual({ kind: "notAllowed", signIn: true });
    expect(mainState({ capabilities: caps, status: null, role: "viewer", access: "operatorPcs" })).toEqual({ kind: "notAllowed", signIn: false });
  });

  it("shows the pages when on, with the desk's problem when it doesn't run", () => {
    expect(mainState({ capabilities: caps, status: on, role: "operator", access: null })).toEqual({ kind: "on", problem: null });
    expect(mainState({ capabilities: caps, status: { enabled: true, running: false, problem: "No sound card" }, role: "admin", access: null })).toEqual({
      kind: "on",
      problem: "No sound card",
    });
    expect(mainState({ capabilities: caps, status: { enabled: true, running: false }, role: "admin", access: null })).toEqual({
      kind: "on",
      problem: "The sound desk isn't running.",
    });
  });

  it("waits for the status, and knows a server without Cantor", () => {
    expect(mainState({ capabilities: caps, status: null, role: "admin", access: null })).toEqual({ kind: "loading" });
    expect(mainState({ capabilities: ["ws", "transept"], status: on, role: "admin", access: null })).toEqual({ kind: "unsupported" });
  });
});

describe("the role", () => {
  it("is the session's, else admin on the server machine and operator elsewhere", () => {
    expect(effectiveRole({ role: "viewer" }, "local")).toBe("viewer");
    expect(effectiveRole({}, "local")).toBe("admin");
    expect(effectiveRole(null, "paired")).toBe("operator");
    expect(effectiveRole(undefined, undefined)).toBe("operator");
  });
});

describe("the header and footer", () => {
  it("reads the desk's state defensively", () => {
    expect(deskInfo(null)).toBeNull();
    expect(deskInfo("nonsense")).toBeNull();
    // Nothing it knows: the server's format, no snapshots.
    expect(deskInfo({})).toEqual({ sampleRate: 48000, block: 64, latencyMs: undefined, snapshots: [] });
    const info = deskInfo({ latency_ms: 2.66, block: 64, snapshots: ["Spoken word", { name: "Band rehearsal" }, 7], snapshot: { name: "Band rehearsal" } });
    // Only the desk's snapshots (bug run 1: a fade kept for another name showed as a snapshot).
    expect(info?.snapshots).toEqual(["Spoken word", "Band rehearsal"]);
    expect(info?.activeSnapshot).toBe("Band rehearsal");
    expect(info?.latencyMs).toBe(2.66);
    expect(deskInfo({ snapshot: "Sunday" })?.activeSnapshot).toBe("Sunday");
    expect(deskInfo({ latency_ms: "fast" })?.latencyMs).toBeUndefined();
    // The engine's rate, load and round trip (as measured, else as calculated).
    expect(deskInfo({ rate: 96000, dsp_load_pct: 31, latency_ms: 1.33, latency: { total_ms: 6.7, measured: null } })).toMatchObject({ sampleRate: 96000, dspPercent: 31, latencyMs: 6.7 });
    expect(deskInfo({ latency: { total_ms: 6.7, measured: 5.9 } })?.latencyMs).toBe(5.9);
  });

  it("never takes an older desk state over a newer one", () => {
    // Bug run 1: a slow GET answered after a newer PATCH answer overwrote it.
    expect(newerState(null, { version: 3, running: true })).toBe(true);
    expect(newerState({ version: 7, running: true }, { version: 5, running: true })).toBe(false);
    expect(newerState({ version: 7, running: true }, { version: 7, running: true })).toBe(true);
    expect(newerState({ version: 7, running: true }, { version: 9, running: true })).toBe(true);
    // Started or stopped since: its version counts again.
    expect(newerState({ version: 70, running: true }, { version: 0, running: false })).toBe(true);
    expect(newerState({ version: 0, running: false }, { version: 2, running: true })).toBe(true);
  });

  it("never takes older Vesper settings over newer ones at the same desk version", () => {
    // Bug run 2: layers, wedges, recall defaults and fades change without moving the desk's
    // version; a slow GET read before a `layers` change brought the old layers back.
    expect(newerState({ version: 7, running: true, configVersion: 4 }, { version: 7, running: true, configVersion: 3 })).toBe(false);
    expect(newerState({ version: 7, running: true, configVersion: 4 }, { version: 7, running: true, configVersion: 4 })).toBe(true);
    expect(newerState({ version: 7, running: true, configVersion: 4 }, { version: 7, running: true, configVersion: 5 })).toBe(true);
    // The desk's version decides first.
    expect(newerState({ version: 7, running: true, configVersion: 4 }, { version: 8, running: true, configVersion: 4 })).toBe(true);
    expect(newerState({ version: 7, running: true, configVersion: 4 }, { version: 6, running: true, configVersion: 9 })).toBe(false);
    // A server without the counter: as before.
    expect(newerState({ version: 7, running: true }, { version: 7, running: true })).toBe(true);
  });

  it("names the snapshot recalled last", () => {
    expect(snapshotLabel({ activeSnapshot: "Sunday 10am" })).toBe("Sunday 10am");
    expect(snapshotLabel({})).toBe("—");
    expect(snapshotLabel(null)).toBe("—");
  });

  it("tells the desk's format and load only while it runs", () => {
    expect(rateText(48000)).toBe("48 kHz");
    expect(rateText(44100)).toBe("44.1 kHz");
    const info = { sampleRate: 48000, block: 64, latencyMs: 2.66, dspPercent: 30.6, snapshots: [] };
    expect(engineLine(info)).toEqual({ format: "48 kHz · 64 samples · 2.7 ms round trip", dsp: "DSP 31%" });
    expect(engineLine({ sampleRate: 48000, block: 128, snapshots: [] })).toEqual({ format: "48 kHz · 128 samples", dsp: null });
    expect(engineLine(null)).toEqual({ format: null, dsp: null });
  });

  it("says how the desk stands", () => {
    expect(deskLine({ kind: "on", problem: null })).toEqual({ status: "ok", text: "The desk is running" });
    expect(deskLine({ kind: "on", problem: "No sound card" })).toEqual({ status: "error", text: "No sound card" });
    expect(deskLine({ kind: "off", canTurnOn: false }).status).toBe("off");
  });

  it("titles the window with the server", () => {
    expect(windowTitle("Vesper Cantor", "Booth A")).toBe("Vesper Cantor — Booth A");
    expect(windowTitle("Vesper Cantor", null)).toBe("Vesper Cantor");
  });
});

describe("the desk falling behind", () => {
  const clock = (ms: number) => `t${ms}`;
  const b = {
    now: true,
    count: 3,
    lastMs: 7.46,
    worstMs: 21.2,
    totalMs: 40,
    thresholdMs: 5,
    sinceMs: 1_000,
  };
  it("says nothing before it first fell behind", () => {
    expect(behindLine(null)).toBeNull();
    expect(behindLine(undefined)).toBeNull();
    expect(behindLine({ ...b, now: false })).toBeNull();
  });
  it("warns while it is behind, with how late", () => {
    const l = behindLine(b, clock)!;
    expect(l.status).toBe("warn");
    expect(l.text).toBe("Desk running behind — 7.5 ms");
    expect(l.title).toContain("Since t1000");
    expect(l.title).toContain("more than 5.0 ms late");
    expect(l.title).toContain("3 times since the desk started, 40 ms in all; the worst block started 21 ms late");
  });
  it("shows the last time's figures, quietly, after", () => {
    const l = behindLine({ ...b, now: false, count: 1, last: { times: 2, lastedMs: 1350, worstMs: 12.25, endedMs: 9_000 } }, clock)!;
    expect(l.status).toBe("off");
    expect(l.text).toBe("Fell behind at t7650 for 1.4 s · worst 12 ms");
    expect(l.title).toContain("ended at t9000 (late 2 times in it)");
    expect(l.title).toContain("Fallen behind once");
  });
});

describe("the shell", () => {
  it("reads the page from the hash", () => {
    expect(pageFromHash("#config/routing")).toBe("config");
    expect(sectionFromHash("#config/routing")).toBe("routing");
    expect(sectionFromHash("#/config")).toBe("");
    // Routing is a section of Config, not a page.
    expect(pageFromHash("#routing")).toBe("console");
    expect(pageFromHash("#/config")).toBe("config");
    expect(pageFromHash("#phones")).toBe("phones");
    expect(pageFromHash("#nope")).toBe("console");
    expect(pageFromHash("")).toBe("console");
  });

  it("knows the admins' pages", () => {
    expect(adminPage("console")).toBe(false);
    expect(adminPage("config")).toBe(true);
    expect(adminPage("phones")).toBe(false);
    expect(adminPage("recordings")).toBe(false);
  });

  it("says how the connection stands", () => {
    expect(connectionBadge("online")).toEqual({ status: "ok", text: "Connected" });
    expect(connectionBadge("reconnecting").status).toBe("warn");
    expect(connectionBadge("revoked").status).toBe("error");
    expect(connectionBadge("idle").text).toBe("Not connected");
  });
});
