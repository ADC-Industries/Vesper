import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VideoClient } from "./videoClient.svelte";
import { needsJpeg } from "./video";

/** A WebSocket that records what is sent; the test opens, feeds and closes it. */
class FakeSocket {
  static OPEN = 1;
  static all: FakeSocket[] = [];
  readyState = 0;
  binaryType = "blob";
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onclose: ((e: { code: number }) => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(s: string) {
    this.sent.push(JSON.parse(s));
  }
  close() {}
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  text(m: unknown) {
    this.onmessage?.({ data: JSON.stringify(m) });
  }
}

beforeEach(() => {
  FakeSocket.all = [];
  vi.stubGlobal("WebSocket", FakeSocket);
  // WebCodecs in a secure context: the client asks for H.264 first.
  vi.stubGlobal("VideoDecoder", class {});
  vi.stubGlobal("isSecureContext", true);
});

afterEach(() => vi.unstubAllGlobals());

function started() {
  const c = new VideoClient(() => "http://10.0.0.5:5555/api/v1/transept/video", ["program", "preview"]);
  c.start();
  const ws = FakeSocket.all.at(-1)!;
  ws.open();
  return { c, ws };
}

describe("VideoClient", () => {
  it("switches to JPEG and subscribes again when the server has no H.264 encoder", () => {
    const { c, ws } = started();
    expect(ws.sent).toEqual([{ type: "subscribe", streams: ["program", "preview"], format: "h264" }]);
    // A stream error without the code (no source yet) keeps H.264.
    ws.text({ type: "streamError", stream: "program", message: "Transept isn't running" });
    expect(c.format).toBe("h264");
    expect(ws.sent).toHaveLength(1);
    ws.text({ type: "streamError", stream: "program", message: "no H.264 encoder opened here", code: "noEncoder" });
    expect(c.format).toBe("jpeg");
    expect(c.note).toContain("server");
    expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program", "preview"], format: "jpeg" });
    // The other stream's copy of the error changes nothing more.
    ws.text({ type: "streamError", stream: "preview", message: "no H.264 encoder opened here", code: "noEncoder" });
    expect(ws.sent).toHaveLength(2);
    c.stop();
  });

  it("stays closed after a 4003 until resumed, then opens again", () => {
    const { c, ws } = started();
    ws.onclose?.({ code: 4003 });
    expect(c.connected).toBe(false);
    expect(FakeSocket.all).toHaveLength(1);
    c.resume();
    expect(FakeSocket.all).toHaveLength(2);
    const again = FakeSocket.all[1]!;
    again.open();
    expect(c.connected).toBe(true);
    // Resuming an open socket does nothing.
    c.resume();
    expect(FakeSocket.all).toHaveLength(2);
    c.stop();
  });
});

describe("needsJpeg", () => {
  it("keys off the code, only while asking for H.264", () => {
    const e = { type: "streamError", stream: "program", message: "x", code: "noEncoder" } as const;
    expect(needsJpeg(e, "h264")).toBe(true);
    expect(needsJpeg(e, "jpeg")).toBe(false);
    expect(needsJpeg({ type: "streamError", stream: "program", message: "x" }, "h264")).toBe(false);
  });
});
