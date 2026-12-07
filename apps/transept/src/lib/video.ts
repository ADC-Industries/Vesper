// The preview video socket's protocol, pure (unit tested): the binary header, what each stream
// does with a picture (decode it, configure the decoder first, or drop it until a keyframe),
// and the H.264-or-JPEG choice. The socket and the decoders are `videoClient.svelte.ts`'s.
//
// Wire format: crates/protocol/README.md, "Transept" ▸ "Preview video".

import { TRANSEPT_VIDEO_HEADER_LEN, type TranseptVideoFormat, type TranseptVideoMessage, type TranseptVideoStream } from "$protocol";

/** The header's version this app reads. */
export const VIDEO_HEADER_VERSION = 1;

/** Stream numbers in the header, in order. */
export const VIDEO_STREAMS: readonly TranseptVideoStream[] = ["program", "preview", "inputs", "vertProgram", "vertPreview"];

/** One binary message: its header and the picture (an H.264 access unit or a JPEG). */
export interface VideoPicture {
  stream: TranseptVideoStream;
  keyframe: boolean;
  /** Pictures of this stream were dropped for this client before this one. */
  discontinuity: boolean;
  generation: number;
  sequence: number;
  /** The engine's frame time, µs. */
  frameTimeUs: number;
  payload: Uint8Array;
}

/** Reads a binary message; null when it is too short, of another version or an unknown stream. */
export function parsePicture(buf: ArrayBuffer): VideoPicture | null {
  if (buf.byteLength < TRANSEPT_VIDEO_HEADER_LEN) return null;
  const v = new DataView(buf);
  if (v.getUint8(0) !== VIDEO_HEADER_VERSION) return null;
  const stream = VIDEO_STREAMS[v.getUint8(1)];
  if (!stream) return null;
  const flags = v.getUint8(2);
  return {
    stream,
    keyframe: (flags & 1) !== 0,
    discontinuity: (flags & 2) !== 0,
    generation: v.getUint32(4, true),
    sequence: Number(v.getBigUint64(8, true)),
    frameTimeUs: Number(v.getBigUint64(16, true)),
    payload: new Uint8Array(buf, TRANSEPT_VIDEO_HEADER_LEN),
  };
}

/** What a stream's pictures are (its last `stream` message). */
export interface StreamConfig {
  generation: number;
  codec: string;
  width: number;
  height: number;
  fps: number;
}

/** What to do with a picture. */
export type PictureAction =
  /** Drop it (no `stream` message yet, another generation, or waiting for a keyframe). */
  | "drop"
  /** Configure the decoder for `config` first, then decode it. */
  | "configure"
  | "decode";

/** The most pictures waiting in a decoder before delta pictures are dropped until a keyframe. */
export const MAX_DECODE_QUEUE = 2;

/**
 * One stream's bookkeeping: the configuration announced, whether the decoder has it, and
 * whether it waits for a keyframe (after joining, a new generation, a discontinuity, a full
 * queue or a decoder error).
 */
export class StreamTracker {
  config: StreamConfig | null = null;
  /** Why the stream has no pictures (`streamError`), until its next `stream` message. */
  error: string | null = null;
  private configured = false;
  private waitKey = true;

  /** A `stream` message: from here on pictures are these (a new generation or codec configures again). */
  announce(m: Extract<TranseptVideoMessage, { type: "stream" }>) {
    const c: StreamConfig = { generation: m.generation, codec: m.codec, width: m.width, height: m.height, fps: m.fps };
    const same = this.config && this.config.generation === c.generation && this.config.codec === c.codec && this.config.width === c.width && this.config.height === c.height;
    this.config = c;
    this.error = null;
    if (!same) {
      this.configured = false;
      this.waitKey = true;
    }
  }

  /**
   * A `streamError` message: no pictures for now (the engine stopped, Transept was turned off,
   * nothing on preview…). The decoder is closed meanwhile, so the stream's next pictures (after
   * their `stream` message, even of the same generation) configure it again from a keyframe.
   */
  fail(message: string) {
    this.error = message;
    this.configured = false;
    this.waitKey = true;
  }

  /** A picture arrived; `queued` is the decoder's queue (`decodeQueueSize`). */
  picture(p: Pick<VideoPicture, "generation" | "keyframe" | "discontinuity">, queued = 0): PictureAction {
    const c = this.config;
    if (!c || p.generation !== c.generation) return "drop";
    if (p.discontinuity && !p.keyframe) this.waitKey = true;
    if (!p.keyframe && queued > MAX_DECODE_QUEUE) this.waitKey = true;
    if (this.waitKey && !p.keyframe) return "drop";
    this.waitKey = false;
    if (!this.configured) {
      this.configured = true;
      return "configure";
    }
    return "decode";
  }

  /** The decoder failed (or was closed): configure again at the next keyframe. */
  decoderFailed() {
    this.configured = false;
    this.waitKey = true;
  }

  /** The socket closed: everything is announced again on the next connection. */
  reset() {
    this.config = null;
    this.configured = false;
    this.waitKey = true;
  }
}

/** The format to ask for first: H.264 where WebCodecs exists (secure context), else JPEG. */
export function initialFormat(env: { hasVideoDecoder: boolean; secure: boolean }): TranseptVideoFormat {
  return env.hasVideoDecoder && env.secure ? "h264" : "jpeg";
}

/** Whether a `stream` message's codec is H.264 (`avc1.…`). */
export function isH264(codec: string): boolean {
  return /^avc1\./i.test(codec);
}

/**
 * The note shown while the video is JPEG because this computer can't decode H.264: on Linux it
 * names the package that brings the decoder (WebKitGTK decodes H.264 through GStreamer's libav
 * plugin).
 */
export function fallbackNote(reason: "noWebCodecs" | "noH264" | "noEncoder", platform: string): string {
  if (reason === "noEncoder") return "Live video at a lower rate: the server has no H.264 video encoder.";
  const linux = /linux/i.test(platform) && !/android/i.test(platform);
  if (linux) return "Live video at a lower rate: install gstreamer1.0-libav on this computer for full video.";
  return reason === "noWebCodecs"
    ? "Live video at a lower rate: this computer's web view has no video decoder."
    : "Live video at a lower rate: this computer has no H.264 video decoder (Windows N editions need the Media Feature Pack).";
}

/** Whether a server message means H.264 can't be sent from there (no encoder opened), so the
 *  socket asks for JPEG instead: keyed off the message's code, not its text. */
export function needsJpeg(m: TranseptVideoMessage, format: TranseptVideoFormat): boolean {
  return format === "h264" && m.type === "streamError" && m.code === "noEncoder";
}

/** The video socket's URL from the REST URL of the same path (`http` → `ws`, `https` → `wss`). */
export function videoSocketUrl(restUrl: string): string {
  const u = new URL(restUrl);
  u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
  return u.toString();
}

/** The video socket's REST URL with this window's site session as `?session=` (a browser's
 *  WebSocket can't send the `X-Vesper-Session` header); unchanged without one. */
export function withSession(restUrl: string, session: string | null | undefined): string {
  if (!session) return restUrl;
  const u = new URL(restUrl);
  u.searchParams.set("session", session);
  return u.toString();
}
