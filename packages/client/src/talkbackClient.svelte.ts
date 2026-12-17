// The talkback microphone in the browser: this PC's microphone (getUserMedia, the browser's echo
// cancelling and noise suppression on) sent up a talkback socket (Cantor's
// `/api/v1/cantor/talkback`) as 10 ms chunks of 16-bit mono PCM at 48 kHz. Opening it (`start`,
// from a click) arms the microphone; whether the desk plays it, and where, is the app's talk
// command, sent as text on the same socket (hold-to-talk: `press` / `release` send the app's
// `talkBody`), so it keeps its order with the microphone and a quick tap's on and off never pass
// each other; the server answers each (`CantorTalkReply`: `talkError`) and turns talk off when
// the socket goes. Talk is sent only while connected: held before the socket opens (or while it
// reconnects), it is sent once it does. One PC talks at a time: the server refuses a second one.
// The wire format is `monitorAudio.ts`'s (unit tested).

import type { CantorTalkReply } from "$protocol";
import { backoffDelay } from "./socket";
import { Chunker, TALK_CHUNK_FRAMES, TALK_RATE, encodeTalkChunk, micProblem, resample, socketUrl } from "./monitorAudio";

export interface TalkbackOptions {
  /** The talk command's body for talking on (`true`) or off (Cantor's `talk`). */
  talkBody?: (on: boolean) => object;
}

/** Shown when the socket closed before it ever opened: refused, or the server not reached (a
 *  browser can't tell which). */
export const TALK_REFUSED =
  "The talkback microphone couldn't connect: another computer's microphone may be connected, Cantor may be off, or the server can't be reached.";

/** Samples handed over by the audio graph at a time (about 21 ms at 48 kHz). */
const PROCESS_FRAMES = 1024;

export class TalkbackClient {
  /** The microphone is open and armed. */
  on = $state(false);
  /** The socket is connected: what is said can reach the desk. */
  connected = $state(false);
  /** Held down: talking. */
  talking = $state(false);
  /** The socket closed before it opened (most likely another computer's microphone is
   *  connected, or Cantor is off); `start` tries again. */
  busy = $state(false);
  /** Why it can't talk (no microphone, not allowed), else null. */
  problem = $state<string | null>(null);
  /** The server refused the last talk command, else null. */
  talkError = $state<string | null>(null);

  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private node: ScriptProcessorNode | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  private ws: WebSocket | null = null;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private sequence = 0;
  private chunker = new Chunker(TALK_CHUNK_FRAMES);
  /** The socket opened at least once since the last start (a close before that: refused). */
  private opened = false;

  constructor(
    private readonly url: () => string,
    private readonly options: TalkbackOptions = {},
  ) {}

  /** Opens the microphone and the socket (from a click: browsers ask for the microphone then). */
  async start(): Promise<void> {
    if (this.on) return;
    this.problem = null;
    this.busy = false;
    if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia || typeof AudioContext === "undefined") {
      this.problem = "This computer can't use a microphone here.";
      return;
    }
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
    } catch (e) {
      this.problem = micProblem(e);
      return;
    }
    this.stream = stream;
    this.ctx ??= new AudioContext({ latencyHint: "interactive", sampleRate: TALK_RATE });
    void this.ctx.resume();
    const ctx = this.ctx;
    this.source = ctx.createMediaStreamSource(stream);
    this.node = ctx.createScriptProcessor(PROCESS_FRAMES, 1, 1);
    this.node.onaudioprocess = (e) => this.send(e.inputBuffer.getChannelData(0), ctx.sampleRate);
    this.source.connect(this.node);
    // (A script processor runs only while connected onward; its output stays silent.)
    this.node.connect(ctx.destination);
    this.on = true;
    this.opened = false;
    this.open();
  }

  /** Closes the microphone and the socket (talking stops first). */
  stop() {
    if (this.talking) this.release();
    this.on = false;
    this.connected = false;
    if (this.retry) clearTimeout(this.retry);
    this.retry = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close(1000);
    this.node?.disconnect();
    this.source?.disconnect();
    this.node = null;
    this.source = null;
    for (const t of this.stream?.getTracks() ?? []) t.stop();
    this.stream = null;
    void this.ctx?.suspend();
  }

  /** Closes everything (the page went away). */
  dispose() {
    this.stop();
    void this.ctx?.close();
    this.ctx = null;
  }

  /** Talk (hold-to-talk: a pointer down): sent now when connected, else once the socket opens
   *  while still held. */
  press() {
    if (!this.on || this.talking) return;
    this.talking = true;
    this.sendTalk(true);
  }

  /** Stop talking (the pointer up or gone). Not connected: nothing to send, the server turned
   *  talk off when the socket went. */
  release() {
    if (!this.talking) return;
    this.talking = false;
    this.sendTalk(false);
  }

  private sendTalk(on: boolean) {
    const ws = this.ws;
    const body = this.options.talkBody?.(on);
    if (!ws || ws.readyState !== 1 || !body) return;
    ws.send(JSON.stringify(body));
  }

  private send(samples: Float32Array, rate: number) {
    const ws = this.ws;
    if (!ws || ws.readyState !== 1) return;
    for (const c of this.chunker.push(resample(samples, rate, TALK_RATE))) {
      ws.send(encodeTalkChunk(c, TALK_RATE, this.sequence));
      this.sequence += c.length;
    }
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
      if (this.ws !== ws) return;
      this.attempt = 0;
      this.opened = true;
      this.connected = true;
      this.busy = false;
      // Held while it connected (the first press opens the microphone): talk now.
      if (this.talking) this.sendTalk(true);
    };
    ws.onmessage = (e) => {
      if (this.ws !== ws || typeof e.data !== "string") return;
      try {
        const r = JSON.parse(e.data) as CantorTalkReply;
        this.talkError = r.error ?? null;
      } catch {
        /* not an answer this client knows */
      }
    };
    ws.onclose = (e) => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.connected = false;
      if (!this.on) return;
      // 4003: the key was revoked or the role lost. Refused before opening (another PC
      // talking, Cantor off): `busy`, and off until started again.
      if (e.code === 4003 || !this.opened) {
        const refused = !this.opened && e.code !== 4003;
        this.stop();
        this.busy = refused;
        if (refused) this.problem = TALK_REFUSED;
      } else this.schedule();
    };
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
