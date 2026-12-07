import { describe, expect, it } from "vitest";
import { CAMERAS_MIN, MIX_MIN, clampMix, storedMix } from "./bottomLayout";

describe("the stream mix's width", () => {
  it("stays between two channels and what leaves the cameras their room", () => {
    // 1366 wide less the left column (about 246): 1120 for the row, Stream & record 360.
    expect(clampMix(100, 1120, 360)).toBe(MIX_MIN);
    expect(clampMix(300.4, 1120, 360)).toBe(300);
    expect(clampMix(900, 1120, 360)).toBe(1120 - CAMERAS_MIN - 360 - 1);
    // A row too narrow for both: the strip keeps its least width.
    expect(clampMix(500, 700, 360)).toBe(MIX_MIN);
  });

  it("is read back from what the PC kept", () => {
    expect(storedMix(null)).toBeNull();
    expect(storedMix("")).toBeNull();
    expect(storedMix("abc")).toBeNull();
    expect(storedMix("-4")).toBeNull();
    expect(storedMix("512.6")).toBe(513);
  });
});
