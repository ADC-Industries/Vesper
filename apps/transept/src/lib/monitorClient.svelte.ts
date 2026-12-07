// The headphones monitor in the browser: the monitor socket (`/api/v1/transept/sound/monitor`)
// played through WebAudio on this PC's default output, behind a small jitter buffer. Off by
// default; its volume is kept per PC. Reconnects by itself while on. The decisions are
// `monitor.ts`'s (unit tested).

import { backoffDelay } from "@vesper/client";
import { STORAGE_PREFIX } from "./config";
import { parseChunk, schedule, storedVolume, volumeGain } from "./monitor";
import { videoSocketUrl } from "./video";

const VOLUME_KEY = `${STORAGE_PREFIX}monitorVolume`;

function readVolume(): number {
  try {
    return storedVolume(localStorage.getItem(VOLUME_KEY));
  } catch {
    return storedVolume(null);
  }
}

export class MonitorClient {
  /** Playing in the headphones. */
  on = $state(false);
  /** Sound is coming from the server. */
  live = $state(false);
  /** What is heard: the soloed sources, else the stream mix. */
  solo = $state(false);
  /** 0–100. */
  volume = $state(readVolume());
  /** Why it can't play (no WebAudio), else null. */
  problem = $state<string | null>(null);

  private ctx: AudioContext | null = null;
  private gain: GainNode | null = null;
  private ws: WebSocket | null = null;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private next = 0;
  private quiet: ReturnType<typeof setTimeout> | null = null;
  /** The server closed it for the role (4003) while on: `resume` turns it back on. */
  private dropped = false;

  constructor(private readonly url: () => string) {}

  /** Starts playing (from a click: browsers start audio only from a gesture). */
  start() {
    this.dropped = false;
    if (this.on) return;
    if (typeof AudioContext === "undefined") {
      this.problem = "This computer can't play sound here.";
      return;
    }
    this.ctx ??= new AudioContext({ latencyHint: "interactive" });
    void this.ctx.resume();
    if (!this.gain) {
      this.gain = this.ctx.createGain();
      this.gain.connect(this.ctx.destination);
    }
    this.gain.gain.value = volumeGain(this.volume);
    this.on = true;
    this.problem = null;
    this.next = 0;
    this.open();
  }

  stop() {
    this.dropped = false;
    this.on = false;
    this.live = false;
    if (this.retry) clearTimeout(this.retry);
    if (this.quiet) clearTimeout(this.quiet);
    this.retry = this.quiet = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close(1000);
    void this.ctx?.suspend();
  }

  /** Closes everything (the page went away). */
  dispose() {
    this.stop();
    void this.ctx?.close();
    this.ctx = null;
    this.gain = null;
  }

  setVolume(v: number) {
    this.volume = Math.min(100, Math.max(0, Math.round(v)));
    try {
      localStorage.setItem(VOLUME_KEY, String(this.volume));
    } catch {
      /* private mode: not kept */
    }
    if (this.gain && this.ctx) this.gain.gain.setTargetAtTime(volumeGain(this.volume), this.ctx.currentTime, 0.02);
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
      if (this.ws === ws) this.attempt = 0;
    };
    ws.onmessage = (e) => {
      if (this.ws !== ws || !(e.data instanceof ArrayBuffer)) return;
      this.play(e.data);
    };
    ws.onclose = (e) => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.live = false;
      if (!this.on) return;
      // 4003: this computer's key was revoked, or it may no longer operate (signed out, set to
      // viewer): off, so the button says so; `resume` turns it back on once it may.
      if (e.code === 4003) {
        this.stop();
        this.dropped = true;
      } else this.schedule();
    };
  }

  /** Turns the monitor back on after the server closed it for the role (4003), once the role
   *  allows it again (a sign-in); nothing when the operator turned it off or it is on. */
  resume() {
    if (!this.dropped || this.on) return;
    this.start();
  }

  private play(data: ArrayBuffer) {
    const ctx = this.ctx;
    const gain = this.gain;
    const c = parseChunk(data);
    if (!ctx || !gain || !c || !c.channels[0]?.length) return;
    const frames = c.channels[0].length;
    const buf = ctx.createBuffer(Math.max(2, c.channels.length), frames, c.rate);
    for (let i = 0; i < buf.numberOfChannels; i++) buf.copyToChannel(c.channels[Math.min(i, c.channels.length - 1)]! as Float32Array<ArrayBuffer>, i);
    const s = schedule(ctx.currentTime, this.next, frames / c.rate);
    this.next = s.next;
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(gain);
    src.start(s.start);
    this.live = true;
    this.solo = c.solo;
    // No chunk for a while: the mix stopped (Transept off).
    if (this.quiet) clearTimeout(this.quiet);
    this.quiet = setTimeout(() => (this.live = false), 1000);
  }

  private schedule() {
    if (!this.on) return;
    this.attempt++;
    this.retry = setTimeout(() => {
      this.retry = null;
      if (this.on) this.open();
    }, backoffDelay(this.attempt));
  }
}
