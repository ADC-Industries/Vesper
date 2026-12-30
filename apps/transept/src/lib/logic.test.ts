import { describe, expect, it } from "vitest";
import type { TranseptStatus } from "$protocol";
import { cantSwitch, connectionBadge, effectiveRole, formatChip, formatText, mainState, pageFromHash } from "./logic";

const on = { enabled: true, running: true };
const caps = ["ws", "site", "transept"];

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

  it("shows the pages when on, with the engine's problem when it doesn't run", () => {
    expect(mainState({ capabilities: caps, status: on, role: "operator", access: null })).toEqual({ kind: "on", problem: null, starting: false });
    expect(mainState({ capabilities: caps, status: { enabled: true, running: false, problem: "no GPU" }, role: "admin", access: null })).toEqual({
      kind: "on",
      problem: "no GPU",
      starting: false,
    });
    expect(mainState({ capabilities: caps, status: { enabled: true, running: false }, role: "admin", access: null })).toMatchObject({ kind: "on" });
  });

  it("waits for the status, and knows a server without Transept", () => {
    expect(mainState({ capabilities: caps, status: null, role: "admin", access: null })).toEqual({ kind: "loading" });
    expect(mainState({ capabilities: ["ws"], status: on, role: "admin", access: null })).toEqual({ kind: "unsupported" });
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

describe("the format chip", () => {
  it("names the running format, else the one set, else nothing", () => {
    expect(formatText({ resolution: "1920x1080", fps: "30" })).toBe("1080p30");
    expect(formatText({ resolution: "1280x720", fps: "59.94" })).toBe("720p59.94");
    const set = { resolution: "3840x2160", fps: "25" } as const;
    const running = { resolution: "1920x1080", fps: "30" } as const;
    expect(formatChip({ format: set, runningFormat: running })?.text).toBe("1080p30");
    expect(formatChip({ format: set })?.text).toBe("2160p25");
    expect(formatChip({ format: set })?.title).toContain("next start");
    expect(formatChip(null)).toBeNull();
    // The design's chip while the vertical version is made.
    expect(formatChip({ format: running, runningFormat: running, vertical: { running: true } })?.text).toBe("1080p30 · + vertical");
    expect(formatText({ resolution: "1080x1920", fps: "30" })).toBe("Vertical 1080p30");
  });
});

describe("the shell", () => {
  it("a switcher that starts is no problem, and greys the buttons with a reason", () => {
    const at = (status: { enabled: boolean; running: boolean; problem?: string }) => mainState({ capabilities: ["transept"], status, role: "operator", access: null });
    expect(at({ enabled: true, running: false })).toEqual({ kind: "on", problem: null, starting: true });
    expect(at({ enabled: true, running: false, problem: "no GPU" })).toEqual({ kind: "on", problem: "no GPU", starting: false });
    expect(at({ enabled: true, running: true })).toEqual({ kind: "on", problem: null, starting: false });
    expect(cantSwitch({ enabled: true })).toBe("The switcher is starting");
    expect(cantSwitch({ enabled: true, problem: "no GPU" })).toBe("The switcher isn't running");
    expect(cantSwitch({ enabled: true, switcher: {} as TranseptStatus["switcher"] })).toBeNull();
    // Not read yet: in doubt nothing is said.
    expect(cantSwitch(null)).toBeNull();
  });

  it("reads the page from the hash", () => {
    expect(pageFromHash("#library")).toBe("library");
    expect(pageFromHash("#/config")).toBe("config");
    expect(pageFromHash("#nope")).toBe("switcher");
    expect(pageFromHash("")).toBe("switcher");
  });

  it("says how the connection stands", () => {
    expect(connectionBadge("online")).toEqual({ status: "ok", text: "Connected" });
    expect(connectionBadge("reconnecting").status).toBe("warn");
    expect(connectionBadge("revoked").status).toBe("error");
    expect(connectionBadge("idle").text).toBe("Not connected");
  });
});
