import { describe, expect, it } from "vitest";
import { MAX_DELAY, MONITOR_HEADER_LEN, TARGET_DELAY, parseChunk, schedule, storedVolume, volumeGain } from "./monitor";

function chunk(flags: number, seq: number, samples: number[]): ArrayBuffer {
  const b = new ArrayBuffer(MONITOR_HEADER_LEN + samples.length * 2);
  const v = new DataView(b);
  v.setUint8(0, 1);
  v.setUint8(1, flags);
  v.setUint8(2, 2);
  v.setUint32(4, 48000, true);
  v.setBigUint64(8, BigInt(seq), true);
  samples.forEach((s, i) => v.setInt16(MONITOR_HEADER_LEN + i * 2, s, true));
  return b;
}

describe("monitor chunks", () => {
  it("are read into planar float channels", () => {
    const c = parseChunk(chunk(1, 1600, [16384, -16384, 0, 32767]))!;
    expect(c.solo).toBe(true);
    expect(c.rate).toBe(48000);
    expect(c.sequence).toBe(1600);
    expect(Array.from(c.channels[0]!)).toEqual([0.5, 0]);
    expect(c.channels[1]![0]).toBe(-0.5);
    expect(c.channels[1]![1]).toBeCloseTo(1, 3);
    expect(parseChunk(chunk(0, 0, []))!.channels[0]!.length).toBe(0);
  });

  it("refuse another version or a short message", () => {
    const b = chunk(0, 0, [1, 2]);
    new DataView(b).setUint8(0, 2);
    expect(parseChunk(b)).toBeNull();
    expect(parseChunk(new ArrayBuffer(8))).toBeNull();
  });
});

describe("scheduling", () => {
  it("starts behind a small buffer and plays chunks back to back", () => {
    const a = schedule(10, 0, 0.033);
    expect(a.start).toBeCloseTo(10 + TARGET_DELAY);
    expect(a.reset).toBe(false);
    const b = schedule(10.02, a.next, 0.033);
    expect(b.start).toBeCloseTo(a.next);
    expect(b.reset).toBe(false);
  });

  it("starts over after an underrun or a backlog", () => {
    expect(schedule(10, 9.9, 0.033)).toMatchObject({ start: 10 + TARGET_DELAY, reset: true });
    const late = schedule(10, 10 + MAX_DELAY + 0.01, 0.033);
    expect(late.start).toBeCloseTo(10 + TARGET_DELAY);
    expect(late.reset).toBe(true);
  });
});

describe("volume", () => {
  it("curves and is kept within 0–100", () => {
    expect(volumeGain(0)).toBe(0);
    expect(volumeGain(100)).toBe(1);
    expect(volumeGain(50)).toBeCloseTo(0.25);
    expect(storedVolume(null)).toBe(70);
    expect(storedVolume("abc")).toBe(70);
    expect(storedVolume("150")).toBe(100);
    expect(storedVolume("33.4")).toBe(33);
  });
});
