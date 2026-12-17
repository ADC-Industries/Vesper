// The headphones' and the talkback microphone's sound on the wire (no browser APIs), shared by
// the apps: the monitor chunks (Transept's `/api/v1/transept/sound/monitor`, Cantor's
// `/api/v1/cantor/headphones`: a 16-byte header, then 16-bit little-endian PCM, interleaved;
// protocol README "Stream mix" and "Cantor"), when each chunk plays behind a small jitter
// buffer that never grows, and the talkback chunks the PC sends up (Cantor's
// `/api/v1/cantor/talkback`, the same header, mono at 48 kHz).

/** The header in front of each chunk. */
export const MONITOR_HEADER_LEN = 16;
/** Header flag: the chunk is the soloed sources (else the stream mix). */
export const MONITOR_SOLO = 1;

/** Aim to play this far behind the newest chunk (seconds): absorbs network jitter. */
export const TARGET_DELAY = 0.08;
/** Further behind than this (a backlog after a stall) and playback jumps back to the target. */
export const MAX_DELAY = 0.25;

export interface MonitorChunk {
  solo: boolean;
  rate: number;
  sequence: number;
  /** One Float32Array per channel. */
  channels: Float32Array[];
}

/** A chunk's header and samples; null for another header version or a short message. */
export function parseChunk(data: ArrayBuffer): MonitorChunk | null {
  if (data.byteLength < MONITOR_HEADER_LEN) return null;
  const v = new DataView(data);
  if (v.getUint8(0) !== 1) return null;
  const flags = v.getUint8(1);
  const n = v.getUint8(2);
  const rate = v.getUint32(4, true);
  if (n < 1 || rate < 8000) return null;
  const sequence = Number(v.getBigUint64(8, true));
  const frames = Math.floor((data.byteLength - MONITOR_HEADER_LEN) / (2 * n));
  const channels = Array.from({ length: n }, () => new Float32Array(frames));
  for (let i = 0; i < frames; i++) {
    for (let c = 0; c < n; c++) {
      channels[c]![i] = v.getInt16(MONITOR_HEADER_LEN + (i * n + c) * 2, true) / 32768;
    }
  }
  return { solo: (flags & MONITOR_SOLO) !== 0, rate, sequence, channels };
}

/**
 * When a chunk of `duration` seconds plays, given the audio clock `now` and where the last
 * one ended (`next`, 0 before any): right after the last one while that keeps the delay
 * between nothing and {@link MAX_DELAY}; after a gap (an underrun), at `now + TARGET_DELAY`
 * again (`reset`). A backlog (a burst after the link stalled: what is already scheduled
 * reaches past {@link MAX_DELAY}) skips the chunk (`skip`: not played, `next` unchanged), so
 * nothing plays over what is already scheduled and the delay comes back down by itself.
 */
export function schedule(now: number, next: number, duration: number): { start: number; next: number; reset: boolean; skip: boolean } {
  const ahead = next - now;
  if (next > 0 && ahead > MAX_DELAY) return { start: next, next, reset: false, skip: true };
  if (next <= 0 || ahead < 0.005) {
    const start = now + TARGET_DELAY;
    return { start, next: start + duration, reset: next > 0, skip: false };
  }
  return { start: next, next: next + duration, reset: false, skip: false };
}

/** Volume (0–100, the slider) → gain: a gentle curve, 50 ≈ −12 dB, 0 silent. */
export function volumeGain(v: number): number {
  const x = Math.min(100, Math.max(0, v)) / 100;
  return x <= 0 ? 0 : x * x;
}

/** The volume kept for this PC (0–100), from what localStorage held. */
export function storedVolume(raw: string | null): number {
  const v = raw === null ? NaN : Number(raw);
  return Number.isFinite(v) ? Math.min(100, Math.max(0, Math.round(v))) : 70;
}

/** The sample rate talkback chunks go up at (the desk's). */
export const TALK_RATE = 48000;

/** Frames in one talkback chunk (10 ms at {@link TALK_RATE}). */
export const TALK_CHUNK_FRAMES = 480;

/** A talkback chunk: the header (version 1, mono, `rate`, `sequence`), then the samples as 16-bit
 *  little-endian PCM (clipped). */
export function encodeTalkChunk(samples: Float32Array, rate: number, sequence: number): ArrayBuffer {
  const buf = new ArrayBuffer(MONITOR_HEADER_LEN + samples.length * 2);
  const v = new DataView(buf);
  v.setUint8(0, 1);
  v.setUint8(1, 0);
  v.setUint8(2, 1);
  v.setUint8(3, 0);
  v.setUint32(4, rate, true);
  v.setBigUint64(8, BigInt(Math.max(0, Math.floor(sequence))), true);
  for (let i = 0; i < samples.length; i++) {
    const x = Math.min(1, Math.max(-1, samples[i] ?? 0));
    v.setInt16(MONITOR_HEADER_LEN + i * 2, Math.round(x * 32767), true);
  }
  return buf;
}

/** `input` at `from` Hz as `to` Hz (linear: plenty for a talkback voice); the same array when
 *  the rates match. */
export function resample(input: Float32Array, from: number, to: number): Float32Array {
  if (from === to || input.length === 0) return input;
  const n = Math.max(1, Math.round((input.length * to) / from));
  const out = new Float32Array(n);
  const step = from / to;
  for (let i = 0; i < n; i++) {
    const x = i * step;
    const a = Math.floor(x);
    const t = x - a;
    const s0 = input[Math.min(a, input.length - 1)] ?? 0;
    const s1 = input[Math.min(a + 1, input.length - 1)] ?? 0;
    out[i] = s0 + (s1 - s0) * t;
  }
  return out;
}

/** Cuts a stream of samples into chunks of `size`: `push` returns the whole chunks now ready,
 *  keeping the rest for the next call. */
export class Chunker {
  private rest = new Float32Array(0);
  constructor(private readonly size: number) {}
  push(samples: Float32Array): Float32Array[] {
    const all = new Float32Array(this.rest.length + samples.length);
    all.set(this.rest);
    all.set(samples, this.rest.length);
    const out: Float32Array[] = [];
    let at = 0;
    for (; at + this.size <= all.length; at += this.size) out.push(all.slice(at, at + this.size));
    this.rest = all.slice(at);
    return out;
  }
}

/** A REST URL (`http(s)://…`) as its WebSocket URL (`ws(s)://…`). */
export function socketUrl(restUrl: string): string {
  const u = new URL(restUrl);
  u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
  return u.toString();
}

/** A socket's REST URL with this window's site session as `?session=` (a browser's WebSocket
 *  can't send the session header); unchanged without one. */
export function withSessionParam(restUrl: string, session: string | null | undefined): string {
  if (!session) return restUrl;
  const u = new URL(restUrl);
  u.searchParams.set("session", session);
  return u.toString();
}

/** Why the microphone can't be used, in words, from getUserMedia's error. */
export function micProblem(e: unknown): string {
  const name = e && typeof e === "object" && "name" in e ? String((e as { name: unknown }).name) : "";
  if (name === "NotAllowedError" || name === "SecurityError") return "This computer didn't allow the microphone.";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "No microphone found on this computer.";
  if (name === "NotReadableError") return "The microphone is in use by another program.";
  return "The microphone couldn't be opened.";
}
