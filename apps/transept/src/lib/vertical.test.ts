import { describe, expect, it } from "vitest";
import type { SceneLayer } from "$protocol";
import { VERTICAL_MODES, defaultFrame, frameOf, placed, verticalBlocked, verticalFollows, verticalOn, windowOf, withFrame, withoutFrame } from "./vertical";

const HD: [number, number] = [1920, 1080];
const layer = (rect: [number, number, number, number], id = 1): SceneLayer => ({ id, source: { kind: "colour", colour: "#000000" }, rect, crop: [0, 0, 1, 1] });
const near = (a: number[], b: number[]) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i]!, 4));

describe("the vertical version's centre crop", () => {
  it("shows the middle 9:16 of a 16:9 scene, as the server does", () => {
    const a = 81 / 256;
    expect(windowOf(HD)).toBeCloseTo(a, 6);
    const f = defaultFrame(layer([0, 0, 1, 1]), HD);
    near(f.rect, [0, 0, 1, 1]);
    near(f.crop, [(1 - a) / 2, 0, (1 + a) / 2, 1]);
  });

  it("cuts a layer where the window cuts it and leaves one outside it with no size", () => {
    const a = 81 / 256;
    const c0 = (1 - a) / 2;
    const f = defaultFrame(layer([0.5, 0.25, 0.5, 0.5]), HD);
    near(f.rect, [(0.5 - c0) / a, 0.25, (c0 + a - 0.5) / a, 0.5]);
    expect(f.crop[0]).toBeCloseTo(0, 6);
    expect(f.crop[2]).toBeCloseTo((c0 + a - 0.5) / 0.5, 4);
    expect(defaultFrame(layer([0.02, 0.02, 0.25, 0.25]), HD).rect[2]).toBe(0);
  });
});

describe("frames placed by hand", () => {
  it("override the centre crop for their layer only, and go back to it", () => {
    const l = layer([0, 0, 1, 1], 4);
    const hand = { layer: 4, rect: [0, 0, 1, 1] as [number, number, number, number], crop: [0.1, 0, 0.42, 1] as [number, number, number, number] };
    expect(frameOf({ vertical: [hand] }, l, HD)).toEqual(hand);
    expect(placed({ vertical: [hand] }, 4)).toBe(true);
    expect(placed({}, 4)).toBe(false);
    const frames = withFrame([hand], { ...hand, crop: [0.123456, 0, 0.5, 1] });
    expect(frames).toEqual([{ ...hand, crop: [0.1235, 0, 0.5, 1] }]);
    expect(withoutFrame(frames, 4)).toEqual([]);
  });
});

describe("the toggle and the pair", () => {
  it("is blocked for operators, vertical programs and while live", () => {
    expect(verticalBlocked({ canEdit: true, resolution: "1920x1080", busy: false })).toBeNull();
    expect(verticalBlocked({ canEdit: false, resolution: "1920x1080", busy: false })).toContain("admin");
    expect(verticalBlocked({ canEdit: true, resolution: "1080x1080", busy: false })).toContain("square");
    expect(verticalBlocked({ canEdit: true, resolution: "1920x1080", busy: true })).toContain("live");
  });

  it("shows the pair only while the version is made", () => {
    const base = { enabled: true, mode: "follow" as const, running: true, width: 1080, height: 1920, transition: { kind: "mix" as const, durationMs: 1000 } };
    expect(verticalOn(null)).toBe(false);
    expect(verticalOn({ vertical: base })).toBe(false);
    expect(verticalOn({ vertical: { ...base, switcher: { program: "a", transition: base.transition, inTransition: false, position: 0, ftb: false, ftbLevel: 0, tally: { program: [], preview: [] } } } })).toBe(true);
  });
});

describe("the modes", () => {
  it("follows program unless switched on its own", () => {
    const base = { enabled: true, running: true, width: 1080, height: 1920, transition: { kind: "mix" as const, durationMs: 1000 } };
    expect(verticalFollows(null)).toBe(true);
    expect(verticalFollows({ vertical: { ...base, mode: "follow" } })).toBe(true);
    expect(verticalFollows({ vertical: { ...base, mode: "separate" } })).toBe(false);
    expect(VERTICAL_MODES.map((m) => m.value)).toEqual(["follow", "separate"]);
  });
});
