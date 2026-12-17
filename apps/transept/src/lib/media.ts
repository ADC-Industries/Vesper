// Previews as IDN media, pure (unit tested): when the app asks for them, the pictures the
// desktop shell hands over (header + I420), each stream's watch that decides when to fall back
// to the video socket's previews, the latency readout and the status shown for support. The
// shell's side is `src-tauri/src/media.rs`; the plumbing is `videoClient.svelte.ts`'s.
//
// Design: docs/TRANSEPT-PLAN.md, "Previews as IDN media".

import type { TranseptVideoStream } from "$protocol";
import { VIDEO_STREAMS } from "./video";

/** The streams the server offers as IDN media (the vertical version's stay on the socket). */
export const IDN_STREAMS: readonly TranseptVideoStream[] = ["program", "preview", "inputs"];

/** Size of the shell's header in front of each picture. */
export const MEDIA_HEADER_LEN = 32;

/** The header's version this app reads. */
export const MEDIA_HEADER_VERSION = 1;

/** A stream that shows no IDN picture this long after it was opened (or lost) falls back. */
export const NO_PICTURE_MS = 6000;

/** The server capability that offers the previews as IDN media. */
export const IDN_MEDIA_CAPABILITY = "transeptIdnMedia";

/** How the previews come: IDN media through the PC's IDN Node, or the video socket's H.264/JPEG. */
export type Transport = "idn" | "web";

/** A status from the shell's receiver of one stream. */
export interface MediaStatus {
  state: "connecting" | "connected" | "lost" | "live" | "failed";
  message?: string;
  /** How the pictures come (IDN's words: `machine` for this machine's shared memory, `squic`, `tcp`…). */
  via?: string;
}

/** One picture from the shell. */
export interface MediaPicture {
  stream: TranseptVideoStream;
  width: number;
  height: number;
  /** The source's frame time, µs since the Unix epoch (0: not known). */
  frameTimeUs: number;
  /** When the shell handed it over, µs since the Unix epoch. */
  handedUs: number;
  /** I420: Y, then Cb and Cr at half size each way. */
  data: Uint8Array<ArrayBuffer>;
}

/** Whether to ask for IDN media at all: in the desktop app, from a server that offers it, on a
 *  web view that can make a `VideoFrame` from samples, and not after it failed here. */
export function wantIdn(env: { tauri: boolean; capability: boolean; videoFrame: boolean; failed: boolean }): boolean {
  return env.tauri && env.capability && env.videoFrame && !env.failed;
}

/** How often, after IDN media failed, the shell's Node connection is looked at again, ms. */
export const IDN_RECHECK_MS = 10_000;

/**
 * After IDN media failed on the Node connection `failedOn` (its generation; null: there was
 * none, no Node on this PC), whether the connection the shell has `now` is another one, so the
 * previews may come as IDN media again: the Launcher restarted or its link moved, which is no
 * failure of IDN media itself. The same connection: no (whatever failed would fail again).
 */
export function nodeRenewed(failedOn: number | null, now: number | undefined): boolean {
  return now !== undefined && now !== failedOn;
}

/** `wanted` split by how each stream comes. */
export function splitStreams(wanted: readonly TranseptVideoStream[], idn: boolean): { idn: TranseptVideoStream[]; web: TranseptVideoStream[] } {
  const viaIdn = idn ? wanted.filter((s) => IDN_STREAMS.includes(s)) : [];
  return { idn: viaIdn, web: wanted.filter((s) => !viaIdn.includes(s)) };
}

/** The largest picture each stream's source is asked for (the preview profile: the panels are
 *  smaller; the multiview is cropped into tiles, so it gets a little more). */
export function mediaMaxSize(stream: TranseptVideoStream): { width: number; height: number } {
  return stream === "inputs" ? { width: 1280, height: 720 } : { width: 960, height: 540 };
}

/** Reads one picture from the shell; null when it is too short, of another version, an unknown
 *  stream, or its samples don't match its size. */
export function parseMediaPicture(buf: ArrayBuffer): MediaPicture | null {
  if (buf.byteLength < MEDIA_HEADER_LEN) return null;
  const v = new DataView(buf);
  if (v.getUint8(0) !== MEDIA_HEADER_VERSION) return null;
  const stream = VIDEO_STREAMS[v.getUint8(1)];
  if (!stream) return null;
  const width = v.getUint32(4, true);
  const height = v.getUint32(8, true);
  const data = new Uint8Array(buf, MEDIA_HEADER_LEN);
  if (width < 2 || height < 2 || data.byteLength !== i420Size(width, height)) return null;
  return {
    stream,
    width,
    height,
    frameTimeUs: Number(v.getBigUint64(16, true)),
    handedUs: Number(v.getBigUint64(24, true)),
    data,
  };
}

/** Bytes of an I420 picture (even sizes). */
export function i420Size(width: number, height: number): number {
  return width * height + 2 * Math.floor(width / 2) * Math.floor(height / 2);
}

/** One stream's IDN media watch: says when it should fall back to the socket's previews. */
export class MediaWatch {
  private since: number;
  private lastPicture: number | null = null;
  private failure: string | null = null;
  lost = false;

  constructor(now: number) {
    this.since = now;
  }

  status(s: MediaStatus, now: number) {
    if (s.state === "failed") this.failure = s.message ? `IDN media failed: ${s.message}` : "IDN media failed";
    else if (s.state === "lost") {
      if (!this.lost) this.since = now;
      this.lost = true;
    } else if (s.state === "live" || s.state === "connected") this.lost = false;
  }

  picture(now: number) {
    this.lastPicture = now;
    this.lost = false;
  }

  /** Why to fall back now (null: keep IDN media). */
  check(now: number): string | null {
    if (this.failure) return this.failure;
    if (this.lastPicture === null && now - this.since >= NO_PICTURE_MS) return "no picture came as IDN media";
    if (this.lost && this.lastPicture !== null && now - Math.max(this.since, this.lastPicture) >= NO_PICTURE_MS)
      return "the IDN source was lost";
    return null;
  }
}

/** The median of the last frames' ages at drawing (ms), for the latency readout. */
export class LatencyMeter {
  private readonly ages: number[] = [];
  constructor(private readonly keep = 30) {}

  add(ms: number) {
    if (!Number.isFinite(ms) || ms < 0 || ms > 60_000) return;
    this.ages.push(ms);
    if (this.ages.length > this.keep) this.ages.shift();
  }

  median(): number | null {
    if (!this.ages.length) return null;
    const s = [...this.ages].sort((a, b) => a - b);
    return Math.round(s[Math.floor(s.length / 2)]!);
  }

  clear() {
    this.ages.length = 0;
  }
}

/** A picture's age when drawn, ms: now against its frame time (µs since the Unix epoch; the
 *  server's and this PC's clocks, so only as good as they agree). Null without a frame time. */
export function ageMs(frameTimeUs: number | null | undefined, nowMs: number): number | null {
  if (!frameTimeUs) return null;
  return nowMs - frameTimeUs / 1000;
}

/** The status shown for support: how the previews come, and why not as IDN media. */
export function transportLabel(t: Transport): string {
  return t === "idn" ? "IDN media" : "web previews";
}
