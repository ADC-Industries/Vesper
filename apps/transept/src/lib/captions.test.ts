import { describe, expect, it } from "vitest";
import type { TranseptCaptionsStatus } from "$protocol";
import { DEFAULT_CAPTIONS, captionsControl, cleanLine, clearText, programNote, programOverlay, setupChanged, setupErrors } from "./captions";

const status = (over: Partial<TranseptCaptionsStatus> = {}, mode: TranseptCaptionsStatus["settings"]["mode"] = "closed"): TranseptCaptionsStatus => ({
  settings: { ...DEFAULT_CAPTIONS, mode },
  on: true,
  lines: [],
  ...over,
});

describe("the Switcher's captions control", () => {
  it("is hidden for a server without captions", () => {
    expect(captionsControl(undefined, true, "admin").shown).toBe(false);
  });
  it("can't be turned on before an admin sets captions up", () => {
    const c = captionsControl(status({ on: false }, "off"), true, "operator");
    expect(c).toMatchObject({ shown: true, setUp: false, canToggle: false, canType: false, where: "Not set up" });
  });
  it("lets operators turn on and type, viewers neither", () => {
    expect(captionsControl(status({}, "both"), true, "operator")).toMatchObject({ canToggle: true, canType: true, where: "CC + picture" });
    expect(captionsControl(status({}, "both"), true, "viewer")).toMatchObject({ canToggle: false, canType: false });
  });
  it("types only while on and the engine runs", () => {
    expect(captionsControl(status({ on: false }), true, "admin").canType).toBe(false);
    expect(captionsControl(status(), false, "admin").canType).toBe(false);
  });
  it("shows the newest line, else the last one sent", () => {
    expect(captionsControl(status({ lines: ["a", "b"], lastLine: "b" }), true, "admin").line).toBe("b");
    expect(captionsControl(status({ lines: [], lastLine: "kept" }), true, "admin").line).toBe("kept");
    expect(captionsControl(status(), true, "admin").line).toBe("");
  });
});

describe("the Program panel", () => {
  it("draws closed captions only (the picture's band is in the video already)", () => {
    expect(programOverlay(status({ lines: ["one", "two", "three"] }, "closed"))).toEqual(["two", "three"]);
    expect(programOverlay(status({ lines: ["one"] }, "both"))).toEqual([]);
    expect(programOverlay(status({ lines: ["one"] }, "picture"))).toEqual([]);
    expect(programOverlay(status({ on: false, lines: ["one"] }))).toEqual([]);
    expect(programOverlay(undefined)).toEqual([]);
  });
  it("notes captions in its heading while on", () => {
    expect(programNote(status({}, "closed"))).toBe("CC on");
    expect(programNote(status({}, "both"))).toBe("CC on");
    expect(programNote(status({}, "picture"))).toBe("Captions on");
    expect(programNote(status({ on: false }))).toBe("");
    expect(programNote(status({}, "off"))).toBe("");
  });
});

describe("lines and the setup", () => {
  it("cleans a typed line as the server does", () => {
    expect(cleanLine("  Please   stand ")).toBe("Please stand");
    expect(cleanLine("   ")).toBeNull();
    expect(cleanLine("a\u0007b")).toBeNull();
    expect(cleanLine("x".repeat(200))).toBe("x".repeat(200));
    expect(cleanLine("x".repeat(201))).toBeNull();
  });
  it("checks the setup's numbers", () => {
    expect(setupErrors(DEFAULT_CAPTIONS)).toEqual({});
    expect(setupErrors({ ...DEFAULT_CAPTIONS, lines: 4 }).lines).toMatch(/1–3/);
    expect(setupErrors({ ...DEFAULT_CAPTIONS, lines: 0 }).lines).toBeDefined();
    expect(setupErrors({ ...DEFAULT_CAPTIONS, clearAfterS: 61 }).clearAfterS).toMatch(/0–60/);
    expect(setupErrors({ ...DEFAULT_CAPTIONS, clearAfterS: 1.5 }).clearAfterS).toBeDefined();
  });
  it("sees a changed setup and words the clearing", () => {
    expect(setupChanged(DEFAULT_CAPTIONS, { ...DEFAULT_CAPTIONS })).toBe(false);
    expect(setupChanged(DEFAULT_CAPTIONS, { ...DEFAULT_CAPTIONS, source: "manual" })).toBe(true);
    expect(clearText(0)).toBe("Never cleared");
    expect(clearText(6)).toBe("Cleared after 6 s of quiet");
  });
});
