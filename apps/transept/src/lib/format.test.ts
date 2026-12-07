import { describe, expect, it } from "vitest";
import type { TranseptFormat } from "$protocol";
import { FRAME_RATES, SIZES, landscape, shapeOf, compositorOf, formatChange, formatDiffers, formatSummary, gpuNote, heavyFormat, lockMessage, restartText, sameFormat } from "./format";

const f = (resolution: TranseptFormat["resolution"], fps: TranseptFormat["fps"]): TranseptFormat => ({ resolution, fps });
const hd = f("1920x1080", "30");

describe("the format's choices", () => {
  it("offers the server's sizes and frame rates, in order", () => {
    expect(SIZES.map((s) => s.value)).toEqual(["1280x720", "1920x1080", "2560x1440", "3840x2160", "1080x1920", "1080x1080"]);
    expect(FRAME_RATES).toEqual(["25", "29.97", "30", "50", "59.94", "60"]);
    expect(SIZES.find((s) => s.value === "1920x1080")?.note).toBe("Recommended");
  });

  it("compares and names formats", () => {
    expect(sameFormat(hd, f("1920x1080", "30"))).toBe(true);
    expect(sameFormat(hd, f("1920x1080", "29.97"))).toBe(false);
    expect(sameFormat(hd, undefined)).toBe(false);
    expect(formatSummary(f("3840x2160", "59.94"))).toBe("4K · 59.94 fps");
  });
});

describe("what a change does", () => {
  it("is nothing for the format set", () => {
    expect(formatChange({ format: hd, running: true, runningFormat: hd }, hd)).toBe("none");
    expect(formatChange(null, hd)).toBe("none");
  });

  it("restarts a running engine at another format", () => {
    expect(formatChange({ format: hd, running: true, runningFormat: hd }, f("1280x720", "30"))).toBe("restart");
    expect(formatChange({ format: hd, running: true, runningFormat: hd }, f("1920x1080", "60"))).toBe("restart");
    expect(restartText(f("1280x720", "60"))).toContain("720p60");
  });

  it("only saves while the engine is stopped, or when it already runs at the format wanted", () => {
    expect(formatChange({ format: hd, running: false }, f("1280x720", "30"))).toBe("save");
    expect(formatChange({ format: f("1280x720", "30"), running: true, runningFormat: hd }, hd)).toBe("save");
  });

  it("shows the format set and the running one while they differ", () => {
    expect(formatDiffers({ format: f("1280x720", "30"), runningFormat: hd })).toBe("Set to 720p30; the engine still runs at 1080p30 until it restarts.");
    expect(formatDiffers({ format: hd, runningFormat: hd })).toBeNull();
    expect(formatDiffers({ format: hd })).toBeNull();
    expect(formatDiffers(null)).toBeNull();
  });
});

describe("the compositor's note", () => {
  it("reads the engine's word and its reason", () => {
    expect(compositorOf("gpu")).toEqual({ kind: "gpu", reason: null });
    expect(compositorOf("cpu")).toEqual({ kind: "cpu", reason: null });
    expect(compositorOf("cpu (no hardware adapter)")).toEqual({ kind: "cpu", reason: "no hardware adapter" });
    expect(compositorOf("cpu: device lost")).toEqual({ kind: "cpu", reason: "device lost" });
    expect(compositorOf(undefined)).toEqual({ kind: "unknown", reason: null });
    expect(compositorOf("vulkan")).toEqual({ kind: "unknown", reason: "vulkan" });
  });

  it("warns about heavy formats on the graphics card", () => {
    expect(heavyFormat(f("3840x2160", "25"))).toBe(true);
    expect(heavyFormat(f("2560x1440", "60"))).toBe(true);
    expect(heavyFormat(f("2560x1440", "30"))).toBe(false);
    expect(heavyFormat(f("1920x1080", "60"))).toBe(false);
    expect(gpuNote("gpu", f("3840x2160", "30"))).toMatchObject({ warn: true });
    expect(gpuNote("gpu", hd)).toEqual({ text: "Transept composites on the graphics card on this computer, with room left for Vesper.", warn: false });
  });

  it("warns about more than 720p30 on the processor, with the engine's reason", () => {
    expect(gpuNote("cpu (no hardware adapter)", hd)).toMatchObject({ warn: true });
    expect(gpuNote("cpu (no hardware adapter)", hd).text).toContain("(no hardware adapter)");
    expect(gpuNote("cpu", f("1280x720", "30"))).toMatchObject({ warn: false });
  });

  it("says it isn't known while the engine is stopped", () => {
    expect(gpuNote(undefined, hd)).toMatchObject({ warn: false });
    expect(gpuNote(undefined, hd).text).toContain("once the engine runs");
  });
});

describe("a refused change", () => {
  it("shows the server's words as a sentence", () => {
    expect(lockMessage("the output can't change while Transept is live")).toBe("The output can't change while Transept is live.");
    expect(lockMessage("Locked while recording.")).toBe("Locked while recording.");
    expect(lockMessage("  ")).toBe("The output can't change right now.");
  });
});

describe("vertical and square programs", () => {
  it("are not landscape and have their own shapes", () => {
    expect(landscape("1920x1080")).toBe(true);
    expect(landscape("1080x1920")).toBe(false);
    expect(landscape("1080x1080")).toBe(false);
    expect(shapeOf("1080x1920")).toEqual({ w: 9, h: 16 });
    expect(shapeOf("1080x1080")).toEqual({ w: 1, h: 1 });
  });

  it("say the vertical version in the summary and weigh it in the GPU note", () => {
    expect(formatSummary(hd, true)).toBe("HD 1080 · 30 fps · plus a vertical version");
    expect(formatSummary(f("1080x1920", "30"), true)).toBe("Vertical 1080 · 30 fps");
    expect(heavyFormat(f("1920x1080", "60"))).toBe(false);
    expect(heavyFormat(f("1920x1080", "60"), true)).toBe(true);
    expect(gpuNote("gpu", f("1920x1080", "60"), true).warn).toBe(true);
  });
});
