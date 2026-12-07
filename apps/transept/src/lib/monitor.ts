// The headphones monitor's decisions (no browser APIs): the monitor socket's chunks
// (`/api/v1/transept/sound/monitor`: a 16-byte header, then 16-bit little-endian PCM,
// interleaved; protocol README "Stream mix") and when each chunk plays, behind a small jitter
// buffer that never grows.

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
 * between nothing and {@link MAX_DELAY}; after a gap (an underrun) or a backlog, at
 * `now + TARGET_DELAY` again (`reset`).
 */
export function schedule(now: number, next: number, duration: number): { start: number; next: number; reset: boolean } {
  const ahead = next - now;
  if (next <= 0 || ahead < 0.005 || ahead > MAX_DELAY) {
    const start = now + TARGET_DELAY;
    return { start, next: start + duration, reset: next > 0 };
  }
  return { start: next, next: next + duration, reset: false };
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
