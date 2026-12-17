// The headphones in the browser, for every app: a monitor socket (Transept's
// `/api/v1/transept/sound/monitor`, Cantor's `/api/v1/cantor/headphones`) played through
// WebAudio on this PC's default output (or the one chosen, `setOutput`, where the browser can pick
// one), behind a small jitter buffer. Off by default; its
// volume is kept per PC (under the app's `volumeKey`). Reconnects by itself while on. The
// decisions are `monitorAudio.ts`'s (unit tested).

import { backoffDelay } from "./socket";
import { parseChunk, schedule, socketUrl, storedVolume, volumeGain } from "./monitorAudio";

function readVolume(key: string): number {
  try {
    return storedVolume(localStorage.getItem(key));
  } catch {
    return storedVolume(null);
  }
}

export interface MonitorOptions {
  /** Where this PC's volume is kept (localStorage key, the app's prefix in it). */
  volumeKey: string;
  /** No chunk for this long (ms) and `live` goes false (default 1000). */
  quietMs?: number;
  /** Where this PC's chosen output device is kept (localStorage key); absent: the default
   *  output only. */
  outputKey?: string;
}

/** An audio output this PC has (`MonitorClient.outputs`). */
export interface AudioOutputDevice {
  /** "" for the system's default. */
  id: string;
  label: string;
}

/** `AudioContext.setSinkId` where the browser has it (Chromium, WebView2; not WebKitGTK). */
type SinkContext = AudioContext & { setSinkId?: (id: string) => Promise<void> };

/** This PC's audio outputs (labels once the browser allows; the default first). */
export async function audioOutputs(): Promise<AudioOutputDevice[]> {
  const list: AudioOutputDevice[] = [{ id: "", label: "This computer's default output" }];
  try {
    const devices = await navigator.mediaDevices.enumerateDevices();
    for (const d of devices) {
      if (d.kind !== "audiooutput" || d.deviceId === "default" || !d.deviceId) continue;
      list.push({ id: d.deviceId, label: d.label || `Output ${list.length}` });
    }
  } catch {
    /* no media devices here */
  }
  return list;
}

/** The browser can play on an output other than the default. */
export const canChooseOutput = () => typeof AudioContext !== "undefined" && "setSinkId" in AudioContext.prototype;

export class MonitorClient {
  /** Playing in the headphones. */
  on = $state(false);
  /** Sound is coming from the server. */
  live = $state(false);
  /** What is heard: the soloed sources (a solo), else the mix. */
  solo = $state(false);
  /** 0–100 (this PC's, as kept). */
  volume = $state(70);
  /** Why it can't play (no WebAudio), else null. */
  problem = $state<string | null>(null);
  /** The chosen output device ("" the system's default; kept per PC under `outputKey`). */
  output = $state("");

  private ctx: AudioContext | null = null;
  private gain: GainNode | null = null;
  private ws: WebSocket | null = null;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private next = 0;
  private quiet: ReturnType<typeof setTimeout> | null = null;
  /** The server closed it for the role (4003) while on: `resume` turns it back on. */
  private dropped = false;

  constructor(
    private readonly url: () => string,
    private readonly options: MonitorOptions,
  ) {
    this.volume = readVolume(options.volumeKey);
    if (options.outputKey) {
      try {
        this.output = localStorage.getItem(options.outputKey) ?? "";
      } catch {
        /* private mode */
      }
    }
  }

  /** This PC's audio outputs ([`audioOutputs`]). */
  outputs(): Promise<AudioOutputDevice[]> {
    return audioOutputs();
  }

  /** Plays on output `id` ("" the default) from now on; kept per PC. */
  async setOutput(id: string): Promise<void> {
    this.output = id;
    if (this.options.outputKey) {
      try {
        localStorage.setItem(this.options.outputKey, id);
      } catch {
        /* private mode: not kept */
      }
    }
    await this.applyOutput();
  }

  private async applyOutput() {
    const ctx = this.ctx as SinkContext | null;
    if (!ctx?.setSinkId) return;
    try {
      await ctx.setSinkId(this.output);
    } catch {
      this.problem = "That output can't be used now; playing on the default.";
    }
  }

  /** Starts playing (from a click: browsers start audio only from a gesture). */
  start() {
    this.dropped = false;
    if (this.on) return;
    if (typeof AudioContext === "undefined") {
      this.problem = "This computer can't play sound here.";
      return;
    }
    if (!this.ctx) {
      this.ctx = new AudioContext({ latencyHint: "interactive" });
      if (this.output) void this.applyOutput();
    }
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
      localStorage.setItem(this.options.volumeKey, String(this.volume));
    } catch {
      /* private mode: not kept */
    }
    if (this.gain && this.ctx) this.gain.gain.setTargetAtTime(volumeGain(this.volume), this.ctx.currentTime, 0.02);
  }

  private open() {
    let ws: WebSocket;
    try {
      ws = new WebSocket(socketUrl(this.url()));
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
    const s = schedule(ctx.currentTime, this.next, frames / c.rate);
    this.next = s.next;
    this.live = true;
    this.solo = c.solo;
    // No chunk for a while: the mix stopped (Transept or Cantor off).
    if (this.quiet) clearTimeout(this.quiet);
    this.quiet = setTimeout(() => (this.live = false), this.options.quietMs ?? 1000);
    // A backlog (a burst after the link stalled): this one is skipped.
    if (s.skip) return;
    const buf = ctx.createBuffer(Math.max(2, c.channels.length), frames, c.rate);
    for (let i = 0; i < buf.numberOfChannels; i++) buf.copyToChannel(c.channels[Math.min(i, c.channels.length - 1)]! as Float32Array<ArrayBuffer>, i);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(gain);
    src.start(s.start);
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
