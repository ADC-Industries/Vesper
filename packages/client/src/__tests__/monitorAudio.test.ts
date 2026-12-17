import { describe, expect, it } from "vitest";
import { Chunker, MAX_DELAY, MONITOR_HEADER_LEN, TARGET_DELAY, encodeTalkChunk, micProblem, parseChunk, resample, schedule, socketUrl, storedVolume, volumeGain, withSessionParam } from "../monitorAudio";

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

  it("starts over after an underrun", () => {
    expect(schedule(10, 9.9, 0.01)).toMatchObject({ start: 10 + TARGET_DELAY, reset: true, skip: false });
  });

  it("skips chunks of a backlog until the delay is back under the limit", () => {
    // A burst after a stall: 10 ms chunks arriving at once.
    let next = 10 + MAX_DELAY - 0.005;
    const a = schedule(10, next, 0.01);
    expect(a).toMatchObject({ start: next, skip: false });
    next = a.next;
    const b = schedule(10, next, 0.01);
    expect(b.skip).toBe(true);
    expect(b.next).toBe(next);
    // Time passes: played again right after the last one, nothing overlapping.
    const c = schedule(10.02, next, 0.01);
    expect(c).toMatchObject({ start: next, skip: false, reset: false });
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

describe("talkback chunks", () => {
  it("encode mono 16-bit PCM behind the monitor header", () => {
    const b = encodeTalkChunk(new Float32Array([0.5, -2, 0]), 48000, 960);
    const v = new DataView(b);
    expect(b.byteLength).toBe(MONITOR_HEADER_LEN + 6);
    expect([v.getUint8(0), v.getUint8(1), v.getUint8(2)]).toEqual([1, 0, 1]);
    expect(v.getUint32(4, true)).toBe(48000);
    expect(Number(v.getBigUint64(8, true))).toBe(960);
    expect([v.getInt16(16, true), v.getInt16(18, true), v.getInt16(20, true)]).toEqual([16384, -32767, 0]);
    // The monitor's own parser reads it back.
    const c = parseChunk(b)!;
    expect(c.channels).toHaveLength(1);
    expect(c.channels[0]![0]).toBeCloseTo(0.5, 3);
  });

  it("resample to 48 kHz and cut into whole chunks", () => {
    const same = new Float32Array([1, 2]);
    expect(resample(same, 48000, 48000)).toBe(same);
    const up = resample(new Float32Array([0, 1, 0, -1]), 24000, 48000);
    expect(up).toHaveLength(8);
    expect(up[1]).toBeCloseTo(0.5);
    expect(resample(new Float32Array(441), 44100, 48000)).toHaveLength(480);
    const c = new Chunker(4);
    expect(c.push(new Float32Array([1, 2, 3]))).toEqual([]);
    const out = c.push(new Float32Array([4, 5, 6, 7, 8, 9]));
    expect(out.map((x) => Array.from(x))).toEqual([
      [1, 2, 3, 4],
      [5, 6, 7, 8],
    ]);
  });

  it("socket URLs and microphone problems", () => {
    expect(socketUrl("https://box.local:5555/api/v1/cantor/talkback?token=k")).toBe("wss://box.local:5555/api/v1/cantor/talkback?token=k");
    expect(withSessionParam("http://10.0.0.5:5555/api/v1/cantor/headphones", "s1")).toBe("http://10.0.0.5:5555/api/v1/cantor/headphones?session=s1");
    expect(withSessionParam("http://10.0.0.5:5555/x", null)).toBe("http://10.0.0.5:5555/x");
    expect(micProblem({ name: "NotAllowedError" })).toMatch(/didn't allow/);
    expect(micProblem({ name: "NotFoundError" })).toMatch(/No microphone/);
    expect(micProblem(new Error("x"))).toMatch(/couldn't be opened/);
  });
});
