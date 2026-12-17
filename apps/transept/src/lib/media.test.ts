import { describe, expect, it } from "vitest";
import { LatencyMeter, MEDIA_HEADER_LEN, MediaWatch, NO_PICTURE_MS, ageMs, i420Size, mediaMaxSize, nodeRenewed, parseMediaPicture, splitStreams, transportLabel, wantIdn } from "./media";

/** A picture as the shell packs it (`src-tauri/src/media.rs`, `pack`). */
function packed(stream: number, width: number, height: number, frameTimeUs = 1_000_000, handedUs = 2_000_000, fill = 7): ArrayBuffer {
  const buf = new ArrayBuffer(MEDIA_HEADER_LEN + i420Size(width, height));
  const v = new DataView(buf);
  v.setUint8(0, 1);
  v.setUint8(1, stream);
  v.setUint32(4, width, true);
  v.setUint32(8, height, true);
  v.setBigUint64(16, BigInt(frameTimeUs), true);
  v.setBigUint64(24, BigInt(handedUs), true);
  new Uint8Array(buf, MEDIA_HEADER_LEN).fill(fill);
  return buf;
}

describe("wantIdn", () => {
  it("asks for IDN media only in the desktop app, from a server offering it, with VideoFrame, not after a failure", () => {
    const ok = { tauri: true, capability: true, videoFrame: true, failed: false };
    expect(wantIdn(ok)).toBe(true);
    expect(wantIdn({ ...ok, tauri: false })).toBe(false);
    expect(wantIdn({ ...ok, capability: false })).toBe(false);
    expect(wantIdn({ ...ok, videoFrame: false })).toBe(false);
    expect(wantIdn({ ...ok, failed: true })).toBe(false);
  });
});

describe("splitStreams", () => {
  it("sends Program, Preview and the multiview as IDN media, the vertical streams over the socket", () => {
    expect(splitStreams(["program", "preview", "inputs", "vertProgram"], true)).toEqual({
      idn: ["program", "preview", "inputs"],
      web: ["vertProgram"],
    });
    expect(splitStreams(["inputs", "preview"], false)).toEqual({ idn: [], web: ["inputs", "preview"] });
  });

  it("asks the sources for preview sizes", () => {
    expect(mediaMaxSize("program")).toEqual({ width: 960, height: 540 });
    expect(mediaMaxSize("inputs")).toEqual({ width: 1280, height: 720 });
  });
});

describe("parseMediaPicture", () => {
  it("reads the shell's header and the I420 samples", () => {
    const p = parseMediaPicture(packed(1, 8, 4, 123_456, 789));
    expect(p).not.toBeNull();
    expect(p!.stream).toBe("preview");
    expect([p!.width, p!.height, p!.frameTimeUs, p!.handedUs]).toEqual([8, 4, 123_456, 789]);
    expect(p!.data.byteLength).toBe(8 * 4 + 2 * 4 * 2);
    expect(p!.data[0]).toBe(7);
  });

  it("refuses short, other-version, unknown-stream or wrongly sized pictures", () => {
    expect(parseMediaPicture(new ArrayBuffer(10))).toBeNull();
    const v2 = packed(0, 8, 4);
    new DataView(v2).setUint8(0, 2);
    expect(parseMediaPicture(v2)).toBeNull();
    expect(parseMediaPicture(packed(9, 8, 4))).toBeNull();
    const short = packed(0, 8, 4).slice(0, MEDIA_HEADER_LEN + 10);
    expect(parseMediaPicture(short)).toBeNull();
  });
});

describe("MediaWatch", () => {
  it("falls back when no picture comes in time", () => {
    const w = new MediaWatch(0);
    w.status({ state: "connecting" }, 100);
    expect(w.check(NO_PICTURE_MS - 1)).toBeNull();
    expect(w.check(NO_PICTURE_MS)).toBe("no picture came as IDN media");
  });

  it("falls back at once when the receiver fails", () => {
    const w = new MediaWatch(0);
    w.status({ state: "failed", message: "no route" }, 10);
    expect(w.check(11)).toBe("IDN media failed: no route");
  });

  it("keeps a live stream, and falls back when it stays lost", () => {
    const w = new MediaWatch(0);
    w.picture(500);
    expect(w.check(100_000)).toBeNull();
    w.status({ state: "lost", message: "gone" }, 200_000);
    expect(w.check(200_000 + NO_PICTURE_MS - 1)).toBeNull();
    expect(w.check(200_000 + NO_PICTURE_MS)).toBe("the IDN source was lost");
    // Back before then: kept.
    const v = new MediaWatch(0);
    v.picture(1);
    v.status({ state: "lost" }, 10);
    v.picture(20);
    expect(v.check(10 + NO_PICTURE_MS * 2)).toBeNull();
  });
});

describe("latency", () => {
  it("is the median of the last ages, ignoring nonsense", () => {
    const m = new LatencyMeter(5);
    expect(m.median()).toBeNull();
    for (const a of [50, 70, 60, -3, Number.NaN, 90_000]) m.add(a);
    expect(m.median()).toBe(60);
    for (const a of [10, 10, 10, 10, 10]) m.add(a);
    expect(m.median()).toBe(10);
  });

  it("is now against the frame time, none without one", () => {
    expect(ageMs(1_000_000_000, 1_000_080)).toBe(80);
    expect(ageMs(0, 5)).toBeNull();
    expect(ageMs(null, 5)).toBeNull();
  });

  it("names how the previews come for support", () => {
    expect(transportLabel("idn")).toBe("IDN media");
    expect(transportLabel("web")).toBe("web previews");
  });
});

describe("going back to IDN media after a failure", () => {
  it("only on another Node connection than the one it failed on", () => {
    // The Launcher restarted: the shell connected again (generation 1 → 2).
    expect(nodeRenewed(1, 2)).toBe(true);
    // The same connection: whatever failed would fail again.
    expect(nodeRenewed(1, 1)).toBe(false);
    // No Node when it failed, one now.
    expect(nodeRenewed(null, 1)).toBe(true);
    // An older shell that doesn't say.
    expect(nodeRenewed(1, undefined)).toBe(false);
    expect(nodeRenewed(null, undefined)).toBe(false);
  });
});
