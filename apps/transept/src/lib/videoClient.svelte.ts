// The preview video socket (`/api/v1/transept/video`) in the browser: one WebSocket beside the
// event socket, the streams subscribed, H.264 decoded with WebCodecs (one `VideoDecoder` per
// stream) or, where it can't be, JPEG pictures on the same socket. Each stream's newest
// picture is drawn on its canvas at the next animation frame. Reconnects by itself.
//
// In the desktop app, from a server that offers them, Program, Preview and the multiview come
// as IDN media instead (`media.ts`, `mediaBackend.ts`): the socket asks for them as `idn`, the
// server answers with the engine's IDN sources, the shell receives them through this PC's IDN
// Node and hands each picture over as I420, drawn as a `VideoFrame` like the decoder's. Any
// failure (no Node, a source that fails or shows no picture in time, a web view that can't make
// the frame) falls back to the socket's H.264 or JPEG, saying why (`transportNote`). It comes
// back to IDN media only when the shell's Node connection is a new one (`nodeRenewed`: the
// Launcher restarted, or a Node is there now that wasn't), looked at every `IDN_RECHECK_MS`;
// a web view that can't make the frame stays on the socket.
//
// The protocol's decisions are `video.ts`'s and `media.ts`'s (unit tested); this is the
// plumbing around them.

import type { TranseptVideoFormat, TranseptVideoMessage, TranseptVideoRequest, TranseptVideoStream } from "$protocol";
import { backoffDelay } from "@vesper/client";
import { StreamTracker, fallbackNote, initialFormat, isH264, needsJpeg, parsePicture, videoSocketUrl, type VideoPicture } from "./video";
import { IDN_RECHECK_MS, LatencyMeter, MediaWatch, ageMs, mediaMaxSize, nodeRenewed, parseMediaPicture, splitStreams, transportLabel, wantIdn, type MediaStatus, type Transport } from "./media";
import type { MediaBackend } from "./mediaBackend";

/** A stream the server had no IDN source for (Transept off, nothing on program yet) asks again
 *  this often. */
const IDN_RETRY_MS = 3000;

/** How often the IDN streams' watches are looked at. */
const WATCH_EVERY_MS = 1000;

type Picture = VideoFrame | ImageBitmap;

/** What a panel shows of its stream. */
export interface StreamView {
  /** Pictures are coming. */
  live: boolean;
  /** Why there are none (the server's `streamError`), else null. */
  error: string | null;
  width: number;
  height: number;
  /** The pictures' age when drawn, ms (median of the last ones; null: not known). */
  latencyMs: number | null;
}

const NO_VIEW: StreamView = { live: false, error: null, width: 0, height: 0, latencyMs: null };

class Stream {
  readonly tracker = new StreamTracker();
  view = $state<StreamView>({ ...NO_VIEW });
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
  readonly latency = new LatencyMeter();
  private latencyShown = 0;
  /** Told after each picture is drawn (IDN media: the shell may send the next). */
  drawn: (() => void) | null = null;
  /** While the stream comes as IDN media: when to fall back. */
  watch: MediaWatch | null = null;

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
    // A decoder's or IDN's frame carries its frame time (µs since the Unix epoch); a JPEG not.
    const age = ageMs("timestamp" in p ? p.timestamp : null, Date.now());
    if (age !== null) this.latency.add(age);
    const now = typeof performance !== "undefined" ? performance.now() : Date.now();
    if (now - this.latencyShown >= 1000) {
      this.latencyShown = now;
      const l = this.latency.median();
      if (l !== this.view.latencyMs) this.view = { ...this.view, latencyMs: l };
    }
    p.close();
    this.drawn?.();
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
    this.latency.clear();
    this.view = { ...NO_VIEW };
  }
}

export class VideoClient {
  /** The format asked for: H.264, or JPEG where this computer can't decode it. */
  format = $state<TranseptVideoFormat>("h264");
  /** Shown while the video is JPEG for want of a decoder (names the Linux package). */
  note = $state<string | null>(null);
  /** The socket is open. */
  connected = $state(false);
  /** How Program, Preview and the multiview come: IDN media or the socket's ("web"). */
  transport = $state<Transport>("web");
  /** Why they aren't IDN media where the app could have asked (null otherwise). */
  transportNote = $state<string | null>(null);

  private readonly streams = new Map<TranseptVideoStream, Stream>();
  private ws: WebSocket | null = null;
  private attempt = 0;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private stopped = true;
  /** The streams asked for as IDN media on this socket. */
  private readonly idn = new Set<TranseptVideoStream>();
  /** IDN media failed here: the socket's previews from now on. */
  private idnFailed = false;
  private readonly idnRetry = new Map<TranseptVideoStream, ReturnType<typeof setTimeout>>();
  private watchTimer: ReturnType<typeof setInterval> | null = null;
  /** The shell's Node connection last told (its generation; null: none yet). */
  private nodeGeneration: number | null = null;
  /** The connection IDN media failed on, while the previews come from the socket. */
  private failedOn: number | null = null;
  /** Looks whether the shell's Node connection was made again (after a failure). */
  private recheckTimer: ReturnType<typeof setInterval> | null = null;

  /** `media`: the desktop shell's IDN media, when this server offers it (null: the socket only). */
  constructor(
    private readonly url: () => string,
    private readonly wanted: TranseptVideoStream[],
    private readonly media: MediaBackend | null = null,
  ) {
    for (const s of wanted) this.streams.set(s, new Stream(s));
  }

  /** A stream's state, for its panel. */
  view(s: TranseptVideoStream): StreamView {
    return this.streams.get(s)?.view ?? { ...NO_VIEW };
  }

  /** The status shown for support: "IDN media" or "web previews". */
  get transportLabel(): string {
    return transportLabel(this.transport);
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
    const videoFrame = typeof VideoFrame !== "undefined";
    if (this.media && wantIdn({ tauri: true, capability: true, videoFrame, failed: this.idnFailed })) {
      this.transport = "idn";
      this.transportNote = null;
      this.media.node().then(
        (n) => {
          this.nodeGeneration = n.generation ?? null;
        },
        (e: unknown) => this.toWeb(reasonOf(e)),
      );
      this.watchTimer = setInterval(() => this.checkWatches(), WATCH_EVERY_MS);
    } else if (this.media && !videoFrame) {
      this.transportNote = "this computer's web view can't show IDN pictures";
    }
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
    this.closeIdn();
    if (this.watchTimer) clearInterval(this.watchTimer);
    this.watchTimer = null;
    this.stopRecheck();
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
      const { idn, web } = splitStreams(this.wanted, this.transport === "idn");
      this.idn.clear();
      for (const s of idn) this.idn.add(s);
      if (web.length) this.send({ type: "subscribe", streams: web, format: this.format });
      if (idn.length) this.send({ type: "subscribe", streams: idn, format: "idn" });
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
      // The server lets the IDN sources go with the socket: asked again when it reopens.
      this.closeIdn();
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
    if (m.type === "idnSource") {
      this.openIdn(st, m.source);
      return;
    }
    if (m.type === "streamError") {
      if (this.idn.has(m.stream)) {
        // No IDN source for now (Transept off, nothing on program yet): asked again shortly.
        this.media?.close(m.stream);
        st.watch = null;
        st.drawn = null;
        this.retryIdn(m.stream);
      }
      // Shown over the panel until the stream's next `stream` message; no picture from before
      // it is drawn after it (the engine stopped, Transept was turned off…).
      st.tracker.fail(m.message);
      st.closeDecoder();
      st.pending?.close();
      st.pending = null;
      st.jpegNext = null;
      st.view = { live: false, error: m.message, width: st.view.width, height: st.view.height, latencyMs: null };
      // No H.264 encoder on the server: every stream switches to JPEG, which still works there.
      if (needsJpeg(m, this.format)) this.toJpeg("noEncoder");
      return;
    }
    if (isH264(m.codec) && this.format === "h264") void this.checkCodec(m.codec);
    st.tracker.announce(m);
    st.view = { live: st.view.live, error: null, width: m.width, height: m.height, latencyMs: st.view.latencyMs };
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
    const web = this.wanted.filter((s) => !this.idn.has(s));
    for (const s of web) {
      const st = this.streams.get(s);
      st?.closeDecoder();
      st?.tracker.reset();
    }
    if (web.length) this.send({ type: "subscribe", streams: web, format: "jpeg" });
  }

  /** A stream's IDN source named: the shell receives it from there. */
  private openIdn(st: Stream, source: string) {
    const media = this.media;
    if (!media || this.transport !== "idn" || !this.idn.has(st.name)) return;
    st.closeDecoder();
    st.tracker.reset();
    st.watch = new MediaWatch(Date.now());
    st.drawn = () => media.ready(st.name);
    if (st.view.error) st.view = { ...st.view, error: null };
    media.open(st.name, source, mediaMaxSize(st.name), (m) => this.idnMessage(st, m)).catch((e: unknown) => this.toWeb(`IDN media didn't open: ${reasonOf(e)}`));
  }

  /** A picture or a status from the shell for `st`. */
  private idnMessage(st: Stream, m: ArrayBuffer | MediaStatus) {
    if (this.transport !== "idn" || !this.idn.has(st.name) || !st.watch) return;
    if (!(m instanceof ArrayBuffer)) {
      st.watch.status(m, Date.now());
      return;
    }
    const p = parseMediaPicture(m);
    if (!p || p.stream !== st.name) return;
    let f: VideoFrame;
    try {
      f = new VideoFrame(p.data, { format: "I420", codedWidth: p.width, codedHeight: p.height, timestamp: p.frameTimeUs });
    } catch {
      this.toWeb("this computer's web view can't show IDN pictures", false);
      return;
    }
    st.watch.picture(Date.now());
    if (st.view.width !== p.width || st.view.height !== p.height) st.view = { ...st.view, width: p.width, height: p.height };
    st.show(f);
  }

  private checkWatches() {
    const now = Date.now();
    for (const s of this.idn) {
      const why = this.streams.get(s)?.watch?.check(now);
      if (why) {
        this.toWeb(why);
        return;
      }
    }
  }

  private retryIdn(s: TranseptVideoStream) {
    if (this.idnRetry.has(s)) return;
    this.idnRetry.set(
      s,
      setTimeout(() => {
        this.idnRetry.delete(s);
        if (!this.stopped && this.transport === "idn" && this.idn.has(s)) this.send({ type: "subscribe", streams: [s], format: "idn" });
      }, IDN_RETRY_MS),
    );
  }

  /** The shell's receivers stopped (the socket closed or the client stops). */
  private closeIdn() {
    for (const t of this.idnRetry.values()) clearTimeout(t);
    this.idnRetry.clear();
    if (!this.idn.size) return;
    this.media?.close();
    for (const s of this.idn) {
      const st = this.streams.get(s);
      if (st) {
        st.watch = null;
        st.drawn = null;
      }
    }
  }

  /** IDN media failed: every stream it carried comes from the socket, until the shell's Node
   *  connection is a new one (`recheck`; never for a web view that can't make the frame). */
  private toWeb(reason: string, recheck = true) {
    if (this.transport === "web" || this.idnFailed) return;
    this.idnFailed = true;
    this.transport = "web";
    this.transportNote = reason;
    if (this.watchTimer) clearInterval(this.watchTimer);
    this.watchTimer = null;
    this.closeIdn();
    const back = [...this.idn];
    this.idn.clear();
    for (const s of back) this.streams.get(s)?.stop();
    if (back.length) this.send({ type: "subscribe", streams: back, format: this.format });
    if (recheck) this.startRecheck();
  }

  private startRecheck() {
    const media = this.media;
    if (!media || this.recheckTimer || this.stopped) return;
    this.failedOn = this.nodeGeneration;
    this.recheckTimer = setInterval(() => {
      media.node().then(
        (n) => {
          if (this.stopped || !this.idnFailed || !this.recheckTimer) return;
          if (nodeRenewed(this.failedOn, n.generation)) this.backToIdn(n.generation ?? null);
        },
        () => {},
      );
    }, IDN_RECHECK_MS);
  }

  private stopRecheck() {
    if (this.recheckTimer) clearInterval(this.recheckTimer);
    this.recheckTimer = null;
  }

  /** The shell's Node connection was made again: the streams IDN media carries come from it
   *  again (asked for on the socket as `idn`, as at the start). */
  private backToIdn(generation: number | null) {
    this.stopRecheck();
    this.nodeGeneration = generation;
    this.idnFailed = false;
    this.transport = "idn";
    this.transportNote = null;
    this.watchTimer = setInterval(() => this.checkWatches(), WATCH_EVERY_MS);
    const { idn } = splitStreams(this.wanted, true);
    for (const s of idn) {
      this.streams.get(s)?.stop();
      this.idn.add(s);
    }
    if (idn.length) this.send({ type: "subscribe", streams: idn, format: "idn" });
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

function reasonOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function platform(): string {
  if (typeof navigator === "undefined") return "";
  const n = navigator as Navigator & { userAgentData?: { platform?: string } };
  return n.userAgentData?.platform || n.platform || n.userAgent || "";
}
