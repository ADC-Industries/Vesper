// The preview video socket (`/api/v1/transept/video`) in the browser: one WebSocket beside the
// event socket, the streams subscribed, H.264 decoded with WebCodecs (one `VideoDecoder` per
// stream) or, where it can't be, JPEG pictures on the same socket. Each stream's newest
// picture is drawn on its canvas at the next animation frame. Reconnects by itself.
//
// The protocol's decisions are `video.ts`'s (unit tested); this is the plumbing around them.

import type { TranseptVideoFormat, TranseptVideoMessage, TranseptVideoRequest, TranseptVideoStream } from "$protocol";
import { backoffDelay } from "@vesper/client";
import { StreamTracker, fallbackNote, initialFormat, isH264, needsJpeg, parsePicture, videoSocketUrl, type VideoPicture } from "./video";

type Picture = VideoFrame | ImageBitmap;

/** What a panel shows of its stream. */
export interface StreamView {
  /** Pictures are coming. */
  live: boolean;
  /** Why there are none (the server's `streamError`), else null. */
  error: string | null;
  width: number;
  height: number;
}

class Stream {
  readonly tracker = new StreamTracker();
  view = $state<StreamView>({ live: false, error: null, width: 0, height: 0 });
  canvas: HTMLCanvasElement | null = null;
  /** Told after each picture is drawn (the Library's thumbnails cut tiles from the multiview). */
  readonly listeners = new Set<(c: HTMLCanvasElement) => void>();
  decoder: VideoDecoder | null = null;
  /** The newest picture not drawn yet. */
  pending: Picture | null = null;
  /** A JPEG being decoded (only the newest waiting one is kept). */
  jpegBusy = false;
  jpegNext: Uint8Array | null = null;
  raf = 0;

  constructor(readonly name: TranseptVideoStream) {}

  show(p: Picture) {
    this.pending?.close();
    this.pending = p;
    if (!this.view.live) this.view = { ...this.view, live: true };
    if (!this.raf && typeof requestAnimationFrame !== "undefined") this.raf = requestAnimationFrame(() => this.draw());
  }

  draw() {
    this.raf = 0;
    const p = this.pending;
    this.pending = null;
    if (!p) return;
    // With listeners but no canvas on the page, an offscreen one holds the picture.
    if (!this.canvas && this.listeners.size && typeof document !== "undefined") this.canvas = document.createElement("canvas");
    const c = this.canvas;
    if (c) {
      const w = "displayWidth" in p ? p.displayWidth : p.width;
      const h = "displayHeight" in p ? p.displayHeight : p.height;
      if (c.width !== w || c.height !== h) {
        c.width = w;
        c.height = h;
      }
      c.getContext("2d")?.drawImage(p, 0, 0, w, h);
      for (const f of this.listeners) f(c);
    }
    p.close();
  }

  closeDecoder() {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
  }

  stop() {
    this.closeDecoder();
    this.pending?.close();
    this.pending = null;
    if (this.raf) cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.jpegNext = null;
    this.tracker.reset();
    this.view = { live: false, error: null, width: 0, height: 0 };
  }
}

export class VideoClient {
  /** The format asked for: H.264, or JPEG where this computer can't decode it. */
  format = $state<TranseptVideoFormat>("h264");
  /** Shown while the video is JPEG for want of a decoder (names the Linux package). */
  note = $state<string | null>(null);
  /** The socket is open. */
  connected = $state(false);

  private readonly streams = new Map<TranseptVideoStream, Stream>();
  private ws: WebSocket | null = null;
  private attempt = 0;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private stopped = true;

  constructor(
    private readonly url: () => string,
    private readonly wanted: TranseptVideoStream[],
  ) {
    for (const s of wanted) this.streams.set(s, new Stream(s));
  }

  /** A stream's state, for its panel. */
  view(s: TranseptVideoStream): StreamView {
    return this.streams.get(s)?.view ?? { live: false, error: null, width: 0, height: 0 };
  }

  /** The canvas a stream draws on (null: none for now). */
  attach(s: TranseptVideoStream, canvas: HTMLCanvasElement | null) {
    const st = this.streams.get(s);
    if (st) st.canvas = canvas;
  }

  /** Calls `fn` with the stream's canvas after each picture drawn; returns the unsubscribe. */
  onDraw(s: TranseptVideoStream, fn: (c: HTMLCanvasElement) => void): () => void {
    const st = this.streams.get(s);
    st?.listeners.add(fn);
    return () => st?.listeners.delete(fn);
  }

  start() {
    if (!this.stopped) return;
    this.stopped = false;
    const hasVideoDecoder = typeof VideoDecoder !== "undefined";
    this.format = initialFormat({ hasVideoDecoder, secure: typeof isSecureContext === "boolean" ? isSecureContext : false });
    if (this.format === "jpeg") this.note = fallbackNote("noWebCodecs", platform());
    this.open();
  }

  /** Opens the socket again after the server closed it for the role (4003), once the role
   *  allows it again (a sign-in); nothing while it is open or reconnecting. */
  resume() {
    if (this.stopped || this.ws || this.retry) return;
    this.attempt = 0;
    this.open();
  }

  stop() {
    this.stopped = true;
    if (this.retry) clearTimeout(this.retry);
    this.retry = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close(1000);
    for (const s of this.streams.values()) s.stop();
    this.connected = false;
  }

  private open() {
    let ws: WebSocket;
    try {
      ws = new WebSocket(videoSocketUrl(this.url()));
    } catch {
      this.schedule();
      return;
    }
    ws.binaryType = "arraybuffer";
    this.ws = ws;
    ws.onopen = () => {
      if (this.ws !== ws) return;
      this.attempt = 0;
      this.connected = true;
      this.send({ type: "subscribe", streams: this.wanted, format: this.format });
    };
    ws.onmessage = (e) => {
      if (this.ws !== ws) return;
      if (typeof e.data === "string") this.text(e.data);
      else if (e.data instanceof ArrayBuffer) this.binary(e.data);
    };
    ws.onclose = (e) => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.connected = false;
      for (const s of this.streams.values()) s.stop();
      // 4003: this computer's key was revoked (the event socket takes the app back to
      // connecting), or it may no longer see Transept (signed out, set to viewer): `resume`
      // opens it again once it may.
      if (!this.stopped && e.code !== 4003) this.schedule();
    };
  }

  private schedule() {
    if (this.stopped) return;
    this.attempt++;
    this.retry = setTimeout(() => {
      this.retry = null;
      if (!this.stopped) this.open();
    }, backoffDelay(this.attempt));
  }

  private send(m: TranseptVideoRequest) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(m));
  }

  private text(data: string) {
    let m: TranseptVideoMessage;
    try {
      m = JSON.parse(data) as TranseptVideoMessage;
    } catch {
      return;
    }
    if (m.type === "error") return;
    const st = this.streams.get(m.stream);
    if (!st) return;
    if (m.type === "streamError") {
      // Shown over the panel until the stream's next `stream` message; no picture from before
      // it is drawn after it (the engine stopped, Transept was turned off…).
      st.tracker.fail(m.message);
      st.closeDecoder();
      st.pending?.close();
      st.pending = null;
      st.jpegNext = null;
      st.view = { live: false, error: m.message, width: st.view.width, height: st.view.height };
      // No H.264 encoder on the server: every stream switches to JPEG, which still works there.
      if (needsJpeg(m, this.format)) this.toJpeg("noEncoder");
      return;
    }
    if (isH264(m.codec) && this.format === "h264") void this.checkCodec(m.codec);
    st.tracker.announce(m);
    st.view = { live: st.view.live, error: null, width: m.width, height: m.height };
  }

  /** The stream's codec can't be decoded here: every stream switches to JPEG on this socket. */
  private async checkCodec(codec: string) {
    let ok = false;
    try {
      ok = (await VideoDecoder.isConfigSupported({ codec, optimizeForLatency: true })).supported === true;
    } catch {
      ok = false;
    }
    if (ok || this.format === "jpeg") return;
    this.toJpeg("noH264");
  }

  /** Every stream switches to JPEG on this socket (subscribed again in it). */
  private toJpeg(reason: "noH264" | "noEncoder") {
    if (this.format === "jpeg") return;
    this.format = "jpeg";
    this.note = fallbackNote(reason, platform());
    for (const s of this.streams.values()) {
      s.closeDecoder();
      s.tracker.reset();
    }
    this.send({ type: "subscribe", streams: this.wanted, format: "jpeg" });
  }

  private binary(buf: ArrayBuffer) {
    const p = parsePicture(buf);
    if (!p) return;
    const st = this.streams.get(p.stream);
    const cfg = st?.tracker.config;
    if (!st || !cfg) return;
    if (cfg.codec === "jpeg") {
      if (st.tracker.picture(p) !== "drop") this.jpeg(st, p.payload);
      return;
    }
    if (this.format !== "h264") return;
    const action = st.tracker.picture(p, st.decoder?.decodeQueueSize ?? 0);
    if (action === "drop") return;
    if (action === "configure" || !st.decoder || st.decoder.state === "closed") {
      if (!this.configure(st, cfg.codec)) return;
    }
    this.decode(st, p);
  }

  private configure(st: Stream, codec: string): boolean {
    try {
      if (!st.decoder || st.decoder.state === "closed") {
        st.decoder = new VideoDecoder({
          output: (f) => st.show(f),
          error: () => {
            // Closed by the error: a new one at the next keyframe.
            st.decoder = null;
            st.tracker.decoderFailed();
          },
        });
      } else {
        st.decoder.reset();
      }
      st.decoder.configure({ codec, optimizeForLatency: true });
      return true;
    } catch {
      st.closeDecoder();
      st.tracker.decoderFailed();
      return false;
    }
  }

  private decode(st: Stream, p: VideoPicture) {
    try {
      st.decoder?.decode(new EncodedVideoChunk({ type: p.keyframe ? "key" : "delta", timestamp: p.frameTimeUs, data: p.payload }));
    } catch {
      st.closeDecoder();
      st.tracker.decoderFailed();
    }
  }

  private jpeg(st: Stream, data: Uint8Array) {
    if (st.jpegBusy) {
      st.jpegNext = data;
      return;
    }
    st.jpegBusy = true;
    createImageBitmap(new Blob([data as BlobPart], { type: "image/jpeg" }))
      .then((b) => {
        if (st.tracker.config && !st.tracker.error) st.show(b);
        else b.close();
      })
      .catch(() => {})
      .finally(() => {
        st.jpegBusy = false;
        const next = st.jpegNext;
        st.jpegNext = null;
        if (next) this.jpeg(st, next);
      });
  }
}

function platform(): string {
  if (typeof navigator === "undefined") return "";
  const n = navigator as Navigator & { userAgentData?: { platform?: string } };
  return n.userAgentData?.platform || n.platform || n.userAgent || "";
}
