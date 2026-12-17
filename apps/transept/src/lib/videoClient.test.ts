import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VideoClient } from "./videoClient.svelte";
import { needsJpeg } from "./video";
import { IDN_RECHECK_MS, MEDIA_HEADER_LEN, NO_PICTURE_MS, i420Size, type MediaStatus } from "./media";
import type { MediaBackend } from "./mediaBackend";
import type { TranseptVideoStream } from "$protocol";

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

/** The shell's IDN media, faked: records what is opened, lets the test send pictures and statuses. */
class FakeMedia implements MediaBackend {
  opened: { stream: string; source: string; max: { width: number; height: number } }[] = [];
  closed: (string | undefined)[] = [];
  readied: string[] = [];
  handlers = new Map<string, (m: ArrayBuffer | MediaStatus) => void>();
  nodeError: string | null = null;
  openError: string | null = null;
  /** The shell's Node connection (undefined: an older shell that doesn't say). */
  generation: number | undefined = undefined;
  node() {
    return this.nodeError ? Promise.reject(new Error(this.nodeError)) : Promise.resolve({ via: "launcher" as const, device: "PC", generation: this.generation });
  }
  open(stream: Parameters<MediaBackend["open"]>[0], source: string, max: { width: number; height: number }, onMessage: (m: ArrayBuffer | MediaStatus) => void) {
    this.opened.push({ stream, source, max });
    this.handlers.set(stream, onMessage);
    return this.openError ? Promise.reject(new Error(this.openError)) : Promise.resolve();
  }
  ready(stream: string) {
    this.readied.push(stream);
  }
  close(stream?: string) {
    this.closed.push(stream);
  }
}

/** A picture as the shell packs it. */
function packed(stream: number, width: number, height: number): ArrayBuffer {
  const buf = new ArrayBuffer(MEDIA_HEADER_LEN + i420Size(width, height));
  const v = new DataView(buf);
  v.setUint8(0, 1);
  v.setUint8(1, stream);
  v.setUint32(4, width, true);
  v.setUint32(8, height, true);
  v.setBigUint64(16, 1_000_000n, true);
  return buf;
}

class FakeFrame {
  static made = 0;
  constructor(
    readonly data: Uint8Array,
    readonly init: { codedWidth: number; codedHeight: number; timestamp: number },
  ) {
    FakeFrame.made++;
  }
  get displayWidth() {
    return this.init.codedWidth;
  }
  get displayHeight() {
    return this.init.codedHeight;
  }
  get timestamp() {
    return this.init.timestamp;
  }
  close() {}
}

function startedIdn(media: FakeMedia, wanted: TranseptVideoStream[] = ["program", "preview", "inputs"]) {
  const c = new VideoClient(() => "http://10.0.0.5:5555/api/v1/transept/video", wanted, media);
  c.start();
  const ws = FakeSocket.all.at(-1)!;
  ws.open();
  return { c, ws };
}

describe("VideoClient with IDN media", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    FakeFrame.made = 0;
    vi.stubGlobal("VideoFrame", FakeFrame);
  });
  afterEach(() => vi.useRealTimers());

  it("asks for the previews as IDN media and opens the sources the server names", async () => {
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media, ["program", "preview", "inputs", "vertProgram"]);
    expect(c.transport).toBe("idn");
    expect(c.transportLabel).toBe("IDN media");
    expect(ws.sent).toEqual([
      { type: "subscribe", streams: ["vertProgram"], format: "h264" },
      { type: "subscribe", streams: ["program", "preview", "inputs"], format: "idn" },
    ]);
    ws.text({ type: "idnSource", stream: "preview", source: "BOX (Transept (Preview))", port: 5962 });
    ws.text({ type: "idnSource", stream: "inputs", source: "BOX (Transept (Multiview))" });
    expect(media.opened).toEqual([
      { stream: "preview", source: "BOX (Transept (Preview))", max: { width: 960, height: 540 } },
      { stream: "inputs", source: "BOX (Transept (Multiview))", max: { width: 1280, height: 720 } },
    ]);
    // A picture becomes a frame; the stream goes live.
    media.handlers.get("preview")!({ state: "live", via: "machine" });
    media.handlers.get("preview")!(packed(1, 8, 4));
    expect(FakeFrame.made).toBe(1);
    expect(c.view("preview").live).toBe(true);
    expect(c.view("preview").width).toBe(8);
    // Pictures keep coming: no fallback.
    vi.advanceTimersByTime(NO_PICTURE_MS / 2);
    media.handlers.get("inputs")!(packed(2, 8, 4));
    vi.advanceTimersByTime(NO_PICTURE_MS / 2);
    media.handlers.get("preview")!(packed(1, 8, 4));
    media.handlers.get("inputs")!(packed(2, 8, 4));
    expect(c.transport).toBe("idn");
    c.stop();
    expect(media.closed).toContain(undefined);
  });

  it("falls back to the socket's previews when the PC has no IDN Node", async () => {
    const media = new FakeMedia();
    media.nodeError = "no IDN Node on this PC";
    const { c, ws } = startedIdn(media);
    await vi.waitFor(() => expect(c.transport).toBe("web"));
    expect(c.transportLabel).toBe("web previews");
    expect(c.transportNote).toContain("no IDN Node");
    expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program", "preview", "inputs"], format: "h264" });
    c.stop();
  });

  it("falls back when a source shows no picture in time, and stays on the socket after a reconnect", () => {
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media);
    ws.text({ type: "idnSource", stream: "program", source: "BOX (Transept)" });
    vi.advanceTimersByTime(NO_PICTURE_MS + 1500);
    expect(c.transport).toBe("web");
    expect(c.transportNote).toBe("no picture came as IDN media");
    expect(media.closed).toContain(undefined);
    expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program", "preview", "inputs"], format: "h264" });
    // A picture still on its way is ignored.
    media.handlers.get("program")!(packed(0, 8, 4));
    expect(FakeFrame.made).toBe(0);
    // Reconnected: everything over the socket.
    ws.onclose?.({ code: 1006 });
    vi.advanceTimersByTime(60_000);
    const again = FakeSocket.all.at(-1)!;
    again.open();
    expect(again.sent).toEqual([{ type: "subscribe", streams: ["program", "preview", "inputs"], format: "h264" }]);
    c.stop();
  });

  it("goes back to IDN media once the shell's Node connection is a new one (the Launcher restarted)", async () => {
    const media = new FakeMedia();
    media.generation = 1;
    const { c, ws } = startedIdn(media);
    await Promise.resolve();
    ws.text({ type: "idnSource", stream: "program", source: "BOX (Transept)" });
    vi.advanceTimersByTime(NO_PICTURE_MS + 1500);
    expect(c.transport).toBe("web");
    // The same connection: stays on the socket.
    await vi.advanceTimersByTimeAsync(IDN_RECHECK_MS * 2);
    expect(c.transport).toBe("web");
    // The Launcher restarted: the shell connected again; IDN media is asked for again.
    media.generation = 2;
    await vi.advanceTimersByTimeAsync(IDN_RECHECK_MS);
    expect(c.transport).toBe("idn");
    expect(c.transportNote).toBeNull();
    expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program", "preview", "inputs"], format: "idn" });
    c.stop();
  });

  it("falls back when the receiver fails or the web view can't make the frame", () => {
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media);
    ws.text({ type: "idnSource", stream: "program", source: "BOX (Transept)" });
    media.handlers.get("program")!({ state: "failed", message: "refused" });
    vi.advanceTimersByTime(1500);
    expect(c.transport).toBe("web");
    expect(c.transportNote).toBe("IDN media failed: refused");
    c.stop();

    vi.stubGlobal(
      "VideoFrame",
      class {
        constructor() {
          throw new TypeError("I420 not supported");
        }
      },
    );
    const m2 = new FakeMedia();
    const s2 = startedIdn(m2);
    s2.ws.text({ type: "idnSource", stream: "preview", source: "BOX (Transept (Preview))" });
    m2.handlers.get("preview")!(packed(1, 8, 4));
    expect(s2.c.transport).toBe("web");
    expect(s2.c.transportNote).toContain("can't show IDN pictures");
    s2.c.stop();
  });

  it("asks again for a source the server had none for (Transept off), without falling back", () => {
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media);
    ws.text({ type: "streamError", stream: "program", message: "Transept is off" });
    expect(c.view("program").error).toBe("Transept is off");
    vi.advanceTimersByTime(3100);
    expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program"], format: "idn" });
    expect(c.transport).toBe("idn");
    c.stop();
  });

  it("asks again every 3 s, never falling back, when Transept stops while its sources are received", () => {
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media);
    ws.text({ type: "idnSource", stream: "program", source: "BOX (Transept)" });
    media.handlers.get("program")!({ state: "live", via: "machine" });
    media.handlers.get("program")!(packed(0, 8, 4));
    // Transept turned off: the receiver loses the source, the server says why.
    media.handlers.get("program")!({ state: "lost", message: "the source went away" });
    vi.advanceTimersByTime(900);
    ws.text({ type: "streamError", stream: "program", message: "Transept is off" });
    expect(media.closed).toContain("program");
    expect(c.view("program").error).toBe("Transept is off");
    const before = ws.sent.length;
    // Off for a while: asked again every 3 s, still as IDN media.
    for (let i = 0; i < 3; i++) {
      vi.advanceTimersByTime(3100);
      expect(ws.sent.at(-1)).toEqual({ type: "subscribe", streams: ["program"], format: "idn" });
      ws.text({ type: "streamError", stream: "program", message: "Transept is off" });
    }
    expect(ws.sent.length).toBe(before + 3);
    vi.advanceTimersByTime(NO_PICTURE_MS * 2);
    expect(c.transport).toBe("idn");
    // On again: the new engine's source is opened.
    vi.advanceTimersByTime(3100);
    ws.text({ type: "idnSource", stream: "program", source: "BOX (Transept)" });
    expect(media.opened.filter((o) => o.stream === "program")).toHaveLength(2);
    media.handlers.get("program")!(packed(0, 8, 4));
    expect(c.transport).toBe("idn");
    c.stop();
  });

  it("stays on the socket without the desktop shell's IDN media or VideoFrame", () => {
    vi.stubGlobal("VideoFrame", undefined);
    const media = new FakeMedia();
    const { c, ws } = startedIdn(media);
    expect(c.transport).toBe("web");
    expect(c.transportNote).toContain("can't show IDN pictures");
    expect(ws.sent).toEqual([{ type: "subscribe", streams: ["program", "preview", "inputs"], format: "h264" }]);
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
