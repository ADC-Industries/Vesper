import { describe, expect, it } from "vitest";
import { StreamTracker, fallbackNote, initialFormat, isH264, parsePicture, videoSocketUrl, withSession } from "./video";

/** A binary message as the server sends it: the 24-byte header, then the payload. */
function msg(o: { version?: number; stream?: number; flags?: number; generation?: number; sequence?: bigint; time?: bigint; payload?: number[] }): ArrayBuffer {
  const payload = o.payload ?? [0, 0, 0, 1, 0x65];
  const buf = new ArrayBuffer(24 + payload.length);
  const v = new DataView(buf);
  v.setUint8(0, o.version ?? 1);
  v.setUint8(1, o.stream ?? 0);
  v.setUint8(2, o.flags ?? 1);
  v.setUint32(4, o.generation ?? 1, true);
  v.setBigUint64(8, o.sequence ?? 7n, true);
  v.setBigUint64(16, o.time ?? 123456n, true);
  new Uint8Array(buf, 24).set(payload);
  return buf;
}

const announce = (generation = 1, codec = "avc1.640C1F", width = 1280, height = 720) =>
  ({ type: "stream", stream: "program", generation, codec, width, height, fps: 30 }) as const;

describe("parsePicture", () => {
  it("reads the header and the picture", () => {
    const p = parsePicture(msg({ stream: 1, flags: 3, generation: 9, sequence: 2n ** 40n, time: 5_000_000n, payload: [1, 2, 3] }));
    expect(p).not.toBeNull();
    expect(p!.stream).toBe("preview");
    expect(p!.keyframe).toBe(true);
    expect(p!.discontinuity).toBe(true);
    expect(p!.generation).toBe(9);
    expect(p!.sequence).toBe(2 ** 40);
    expect(p!.frameTimeUs).toBe(5_000_000);
    expect([...p!.payload]).toEqual([1, 2, 3]);
  });

  it("reads the flags apart and the inputs stream", () => {
    const p = parsePicture(msg({ stream: 2, flags: 0 }))!;
    expect(p.stream).toBe("inputs");
    expect(p.keyframe).toBe(false);
    expect(p.discontinuity).toBe(false);
  });

  it("refuses short messages, other versions and unknown streams", () => {
    expect(parsePicture(new ArrayBuffer(10))).toBeNull();
    expect(parsePicture(msg({ version: 2 }))).toBeNull();
    expect(parsePicture(msg({ stream: 5 }))).toBeNull();
  });
});

describe("StreamTracker", () => {
  it("drops pictures before the stream message and of another generation", () => {
    const t = new StreamTracker();
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("drop");
    t.announce(announce(2));
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 2, keyframe: true, discontinuity: false })).toBe("configure");
  });

  it("waits for a keyframe on joining, then configures once and decodes", () => {
    const t = new StreamTracker();
    t.announce(announce());
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("configure");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("decode");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("decode");
  });

  it("configures again for a new generation or codec, not for the same stream message again", () => {
    const t = new StreamTracker();
    t.announce(announce(1));
    t.picture({ generation: 1, keyframe: true, discontinuity: false });
    t.announce(announce(1));
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("decode");
    t.announce(announce(2));
    expect(t.picture({ generation: 2, keyframe: false, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 2, keyframe: true, discontinuity: false })).toBe("configure");
    t.announce(announce(2, "avc1.4D401F"));
    expect(t.picture({ generation: 2, keyframe: true, discontinuity: false })).toBe("configure");
  });

  it("a discontinuity on a delta picture waits for the next keyframe; on a keyframe it decodes", () => {
    const t = new StreamTracker();
    t.announce(announce());
    t.picture({ generation: 1, keyframe: true, discontinuity: false });
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: true })).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: true })).toBe("decode");
  });

  it("drops delta pictures until a keyframe while the decoder's queue is full", () => {
    const t = new StreamTracker();
    t.announce(announce());
    t.picture({ generation: 1, keyframe: true, discontinuity: false });
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false }, 2)).toBe("decode");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false }, 3)).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false }, 0)).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false }, 3)).toBe("decode");
  });

  it("after a decoder error configures again at the next keyframe", () => {
    const t = new StreamTracker();
    t.announce(announce());
    t.picture({ generation: 1, keyframe: true, discontinuity: false });
    t.decoderFailed();
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("configure");
  });

  it("keeps a stream error until the next stream message", () => {
    const t = new StreamTracker();
    t.fail("Transept isn't running");
    expect(t.error).toBe("Transept isn't running");
    t.announce(announce());
    expect(t.error).toBeNull();
  });

  it("after the engine stopped resumes from a keyframe with the decoder configured again", () => {
    const t = new StreamTracker();
    t.announce(announce());
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("configure");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("decode");
    t.fail("the engine is restarting");
    expect(t.error).toBe("the engine is restarting");
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("drop");
    // Back (the same generation: nothing on preview for a while): announced again, a keyframe.
    t.announce(announce());
    expect(t.error).toBeNull();
    expect(t.picture({ generation: 1, keyframe: false, discontinuity: false })).toBe("drop");
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("configure");
  });

  it("forgets everything when the socket closes", () => {
    const t = new StreamTracker();
    t.announce(announce());
    t.picture({ generation: 1, keyframe: true, discontinuity: false });
    t.reset();
    expect(t.config).toBeNull();
    expect(t.picture({ generation: 1, keyframe: true, discontinuity: false })).toBe("drop");
  });

  it("treats every JPEG as a keyframe", () => {
    const t = new StreamTracker();
    t.announce(announce(3, "jpeg"));
    expect(t.picture({ generation: 3, keyframe: true, discontinuity: false })).toBe("configure");
    expect(t.picture({ generation: 3, keyframe: true, discontinuity: true })).toBe("decode");
  });
});

describe("format choice", () => {
  it("asks for H.264 only with WebCodecs in a secure context", () => {
    expect(initialFormat({ hasVideoDecoder: true, secure: true })).toBe("h264");
    expect(initialFormat({ hasVideoDecoder: false, secure: true })).toBe("jpeg");
    expect(initialFormat({ hasVideoDecoder: true, secure: false })).toBe("jpeg");
  });

  it("knows H.264 codec strings", () => {
    expect(isH264("avc1.4D401F")).toBe(true);
    expect(isH264("jpeg")).toBe(false);
  });

  it("names the Linux package in the note", () => {
    expect(fallbackNote("noH264", "Linux x86_64")).toContain("gstreamer1.0-libav");
    expect(fallbackNote("noWebCodecs", "Linux")).toContain("gstreamer1.0-libav");
    expect(fallbackNote("noH264", "Win32")).toContain("Media Feature Pack");
    expect(fallbackNote("noWebCodecs", "Win32")).not.toContain("gstreamer");
  });

  it("makes the socket URL from the REST URL", () => {
    expect(videoSocketUrl("http://10.0.0.5:5555/api/v1/transept/video?token=k")).toBe("ws://10.0.0.5:5555/api/v1/transept/video?token=k");
    expect(videoSocketUrl("https://box.local:5555/api/v1/transept/video")).toBe("wss://box.local:5555/api/v1/transept/video");
  });

  it("puts the signed-in session in the query, and nothing without one", () => {
    const rest = "http://10.0.0.5:5555/api/v1/transept/video?token=k";
    expect(withSession(rest, "s1")).toBe("http://10.0.0.5:5555/api/v1/transept/video?token=k&session=s1");
    expect(videoSocketUrl(withSession(rest, "s1"))).toBe("ws://10.0.0.5:5555/api/v1/transept/video?token=k&session=s1");
    expect(withSession(rest, null)).toBe(rest);
    expect(withSession(rest, "")).toBe(rest);
  });
});
